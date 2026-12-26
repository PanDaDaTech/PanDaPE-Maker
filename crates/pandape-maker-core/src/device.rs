//! Removable device discovery.
//!
//! Everything the U-disk page needs about a target comes from here: the drive
//! letter, the volume label, the file system, the hardware model, and — most
//! importantly — **which physical disk the volume lives on**. Partitioning and
//! QEMU both address the disk, not the volume, so the mapping has to be right or
//! the wrong device gets wiped.
//!
//! ## Two layers
//!
//! A target is a *volume*, and a volume sits on a *disk*. The two disagree
//! about almost everything interesting, so the questions are answered at the
//! layer that can actually see the answer:
//!
//! * the volume walk ([`enumerate`]) supplies the letter, label and file
//!   system, which exist only on the volume, and the extent map that says which
//!   disk it is on;
//! * [`crate::disk`] supplies the capacity, the model and the media type, which
//!   belong to the whole drive. A volume cannot see past its own partition: a
//!   32 GB stick holding one 16 GB partition reports 16 GB from the volume and
//!   32 GB from the disk, and only the second number answers "is this too big
//!   to be a U-disk".
//!
//! The disk part is best-effort. Where it declines to answer — a driver that
//! will not hand out a descriptor, a machine that refuses `GENERIC_READ` on the
//! disk — the volume's own answer is used instead, so a listing still works
//! where the deeper probe cannot run.

use crate::disk::{self, PhysicalDisk};
use crate::wide::{from_wide_string, to_wide};

/// Re-exported so a caller can name a [`DriveInfo`]'s media without reaching
/// into [`crate::disk`] for it — the same courtesy [`BusType`] already gets by
/// living here.
pub use crate::disk::MediaType;

/// Transport the device is attached by.
///
/// `Unknown` is the default: a caller that has not managed to ask the hardware
/// anything yet should say so rather than claim SATA.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BusType {
    #[default]
    Unknown,
    Scsi,
    Atapi,
    Ata,
    Ieee1394,
    Ssa,
    Fibre,
    Usb,
    Raid,
    Iscsi,
    Sas,
    Sata,
    Sd,
    Mmc,
    Virtual,
    FileBacked,
    Spaces,
    Nvme,
    Other,
}

impl BusType {
    /// Maps the `STORAGE_DEVICE_DESCRIPTOR` bus value onto the enum.
    ///
    /// `pub(crate)` because [`crate::disk`] reads the same field off the disk
    /// handle, where the volume-level list of extents is not available.
    pub(crate) fn from_raw(value: u32) -> BusType {
        match value {
            0 => BusType::Unknown,
            1 => BusType::Scsi,
            2 => BusType::Atapi,
            3 => BusType::Ata,
            4 => BusType::Ieee1394,
            5 => BusType::Ssa,
            6 => BusType::Fibre,
            7 => BusType::Usb,
            8 => BusType::Raid,
            9 => BusType::Iscsi,
            10 => BusType::Sas,
            11 => BusType::Sata,
            12 => BusType::Sd,
            13 => BusType::Mmc,
            14 => BusType::Virtual,
            15 => BusType::FileBacked,
            16 => BusType::Spaces,
            17 => BusType::Nvme,
            _ => BusType::Other,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            BusType::Usb => "USB",
            BusType::Sata => "SATA",
            BusType::Ata => "ATA",
            BusType::Nvme => "NVMe",
            BusType::Sd | BusType::Mmc => "读卡器",
            BusType::Virtual => "虚拟磁盘",
            _ => "",
        }
    }
}

// `GetDriveTypeW` results.
/// The letter exists but nothing is mounted on it.
const DRIVE_NO_ROOT_DIR: u32 = 1;
const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_REMOTE: u32 = 4;
const DRIVE_CDROM: u32 = 5;
const DRIVE_RAMDISK: u32 = 6;

/// `DRIVE_FIXED`. Production code never has to name it — a fixed disk is
/// simply *not* [`DRIVE_REMOVABLE`], which is what [`DriveInfo::accept`]
/// filters on — but the tests build one to show that a USB-bus SSD is offered
/// only once "显示所有设备" is on.
#[cfg(test)]
const DRIVE_FIXED: u32 = 3;

/// Capacity above which a device is hidden unless "show all" is on.
pub const DEFAULT_CAPACITY_LIMIT: u64 = 256 * 1024 * 1024 * 1024;

/// One selectable target.
#[derive(Debug, Clone, PartialEq)]
pub struct DriveInfo {
    pub letter: char,
    /// `E:\`
    pub root: String,
    pub label: String,
    pub file_system: String,
    /// Vendor plus product, as reported by the storage descriptor.
    pub model: String,
    /// Physical drive number, or -1 when it could not be determined.
    pub physical_disk: i32,
    pub total_bytes: u64,
    pub free_bytes: u64,
    pub bus: BusType,
    pub drive_type: u32,
    /// What kind of storage backs the volume, from [`crate::disk`].
    ///
    /// `Unknown` whenever the disk would not answer, which is a different
    /// statement from "spinning" — see [`MediaType::detect`].
    pub media: MediaType,
    /// The physical disk's own capacity, or 0 when the disk would not answer.
    ///
    /// Kept beside [`Self::total_bytes`] rather than replacing it because both
    /// are shown: the volume's size is what the file system offers, the disk's
    /// is what the drive is.
    pub disk_bytes: u64,
}

impl DriveInfo {
    /// `金士顿 DTX (E:)`
    pub fn display_name(&self) -> String {
        if self.model.is_empty() {
            format!("可移动设备 ({}:)", self.letter)
        } else {
            format!("{} ({}:)", self.model, self.letter)
        }
    }

    /// `(E:)`
    pub fn letter_text(&self) -> String {
        format!("{}:", self.letter)
    }

    /// `28.9 GB 可用`
    pub fn free_text(&self) -> String {
        format!("{} 可用", human_size(self.free_bytes))
    }

    /// `32 GB`
    pub fn capacity_text(&self) -> String {
        human_size(self.total_bytes)
    }

    /// The one-line meta summary used on the device row.
    pub fn meta_text(&self) -> String {
        // NBSP before the middle dot keeps the separator glued to the preceding
        // value, so a wrapped line can never start with a lone `·`.
        format!(
            "{}\u{00A0}· {} 可用\u{00A0}· {}\u{00A0}· {}",
            self.capacity_text(),
            human_size(self.free_bytes),
            self.file_system,
            if self.label.is_empty() { "无卷标" } else { &self.label }
        )
    }

    pub fn is_removable(&self) -> bool {
        self.drive_type == DRIVE_REMOVABLE
    }

    pub fn is_usb(&self) -> bool {
        self.bus == BusType::Usb
    }

    /// Whether this device should appear in the picker.
    ///
    /// * "show all" off — removable media only, and no larger than 256 GB. This
    ///   is the safe default that stops a user pointing the tool at the system
    ///   disk.
    /// * "show all" on — anything on the USB bus, regardless of capacity, which
    ///   is what USB SSDs and some enclosures need to be visible at all.
    ///
    /// The limit is measured against [`Self::disk_bytes`] when the disk
    /// answered, not against [`Self::total_bytes`]. A 512 GB drive whose single
    /// partition is 200 GB is a 512 GB drive, and offering it under a rule that
    /// says "nothing over 256 GB" would be measuring the wrong object.
    pub fn accept(&self, show_all: bool) -> bool {
        let capacity = self.whole_disk_bytes();
        if show_all {
            self.is_usb() || self.is_removable()
        } else {
            self.is_removable() && capacity <= DEFAULT_CAPACITY_LIMIT
        }
    }

    /// The drive's capacity, falling back to the volume's when the disk would
    /// not answer.
    pub fn whole_disk_bytes(&self) -> u64 {
        if self.disk_bytes > 0 {
            self.disk_bytes
        } else {
            self.total_bytes
        }
    }

    /// `\\.\E:` — the device path the Win32 volume calls need.
    pub fn device_path(&self) -> String {
        format!(r"\\.\{}:", self.letter)
    }
}

/// Formats a byte count the way the interface shows it.
pub fn human_size(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    let value = bytes as f64;

    if bytes == 0 {
        return "0 B".to_string();
    }
    if value >= KIB * KIB * KIB {
        let gib = value / (KIB * KIB * KIB);
        return if gib < 10.0 {
            format!("{gib:.1} GB")
        } else {
            format!("{gib:.0} GB")
        };
    }
    if value >= KIB * KIB {
        return format!("{:.0} MB", value / (KIB * KIB));
    }
    if value >= KIB {
        return format!("{:.0} KB", value / KIB);
    }
    format!("{bytes} B")
}

/// Translates the handful of vendors that show up most often.
fn localise_vendor(model: &str) -> String {
    const KNOWN: &[(&str, &str)] = &[
        ("Kingston", "金士顿"),
        ("SanDisk", "闪迪"),
        ("Samsung", "三星"),
        ("Netac", "朗科"),
        ("Lexar", "雷克沙"),
        ("Toshiba", "东芝"),
        ("Kioxia", "铠侠"),
        ("Verbatim", "威宝"),
        ("Teclast", "台电"),
        ("Lenovo", "联想"),
        ("Aigo", "爱国者"),
        ("ADATA", "威刚"),
        ("PNY", "必恩威"),
        ("Micron", "美光"),
        ("Crucial", "英睿达"),
    ];

    let mut out = model.to_string();
    for (english, chinese) in KNOWN {
        if out.to_lowercase().starts_with(&english.to_lowercase()) {
            out = out.replacen(english, chinese, 1);
            break;
        }
    }
    out
}

/// Collapses the vendor/product pair into one displayable model string.
pub fn compose_model(vendor: &str, product: &str) -> String {
    let vendor = vendor.trim();
    let product = product.trim();

    let combined = match (vendor.is_empty(), product.is_empty()) {
        (true, true) => String::new(),
        (false, true) => vendor.to_string(),
        (true, false) => product.to_string(),
        (false, false) => {
            // Many descriptors repeat the vendor inside the product string.
            if product.to_lowercase().starts_with(&vendor.to_lowercase()) {
                product.to_string()
            } else {
                format!("{vendor} {product}")
            }
        }
    };

    let cleaned = combined.split_whitespace().collect::<Vec<_>>().join(" ");
    // Guard against descriptors that are nothing but padding.
    if cleaned.chars().all(|c| c == ' ' || c == '\0') {
        String::new()
    } else {
        localise_vendor(&cleaned)
    }
}

// --- Win32 ------------------------------------------------------------------

const GENERIC_READ: u32 = 0x8000_0000;
const FILE_SHARE_READ: u32 = 0x0000_0001;
const FILE_SHARE_WRITE: u32 = 0x0000_0002;
const OPEN_EXISTING: u32 = 3;
const INVALID_HANDLE_VALUE: isize = -1;

/// `IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS`.
const IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS: u32 = 0x0056_0000;
/// `IOCTL_STORAGE_QUERY_PROPERTY`.
const IOCTL_STORAGE_QUERY_PROPERTY: u32 = 0x002D_1400;
/// `StorageDeviceProperty`.
const STORAGE_DEVICE_PROPERTY: u32 = 0;
/// `PropertyStandardQuery`.
const PROPERTY_STANDARD_QUERY: u32 = 0;

#[link(name = "kernel32")]
extern "system" {
    fn GetLogicalDriveStringsW(buffer_length: u32, buffer: *mut u16) -> u32;
    fn GetDriveTypeW(root: *const u16) -> u32;
    fn GetVolumeInformationW(
        root: *const u16,
        volume_name: *mut u16,
        volume_name_size: u32,
        serial: *mut u32,
        max_component: *mut u32,
        flags: *mut u32,
        file_system: *mut u16,
        file_system_size: u32,
    ) -> i32;
    fn GetDiskFreeSpaceExW(
        directory: *const u16,
        free_available: *mut u64,
        total: *mut u64,
        total_free: *mut u64,
    ) -> i32;
    fn CreateFileW(
        file_name: *const u16,
        desired_access: u32,
        share_mode: u32,
        security: *mut core::ffi::c_void,
        creation: u32,
        flags: u32,
        template: *mut core::ffi::c_void,
    ) -> *mut core::ffi::c_void;
    fn DeviceIoControl(
        device: *mut core::ffi::c_void,
        code: u32,
        in_buffer: *mut core::ffi::c_void,
        in_size: u32,
        out_buffer: *mut core::ffi::c_void,
        out_size: u32,
        returned: *mut u32,
        overlapped: *mut core::ffi::c_void,
    ) -> i32;
    fn CloseHandle(handle: *mut core::ffi::c_void) -> i32;
}

/// Lists the devices the picker should offer.
pub fn list(show_all: bool) -> Vec<DriveInfo> {
    enumerate()
        .into_iter()
        .filter(|drive| drive.accept(show_all))
        .collect()
}

/// Lists every mounted volume that could plausibly be a target.
pub fn enumerate() -> Vec<DriveInfo> {
    enumerate_on(&disk::disks())
}

/// [`enumerate`] against a disk table the caller already has.
///
/// Split out for two reasons: [`unmounted`] needs the same walk and the same
/// table, and every rule below — the disk's answer winning over the volume's,
/// the fallback when it declines — becomes testable against a table written by
/// hand instead of a machine that happens to have the right drive plugged in.
fn enumerate_on(disks: &[PhysicalDisk]) -> Vec<DriveInfo> {
    let mut buffer = vec![0u16; 1024];
    // SAFETY: `buffer` is a valid writable buffer of `buffer.len()` elements.
    let length = unsafe { GetLogicalDriveStringsW(buffer.len() as u32, buffer.as_mut_ptr()) };
    if length == 0 {
        return Vec::new();
    }

    let mut drives = Vec::new();
    for root in split_multi_string(&buffer[..length as usize]) {
        let Some(letter) = root.chars().next() else {
            continue;
        };
        if !letter.is_ascii_alphabetic() {
            continue;
        }
        let root_wide = to_wide(&root);

        // SAFETY: `root_wide` is a NUL terminated UTF-16 buffer.
        let drive_type = unsafe { GetDriveTypeW(root_wide.as_ptr()) };
        if matches!(
            drive_type,
            DRIVE_NO_ROOT_DIR | DRIVE_REMOTE | DRIVE_CDROM | DRIVE_RAMDISK
        ) {
            continue;
        }

        let mut label = [0u16; 64];
        let mut file_system = [0u16; 16];
        let mut serial: u32 = 0;
        let mut max_component: u32 = 0;
        let mut flags: u32 = 0;
        // SAFETY: every pointer below references a valid buffer of the size we
        // pass alongside it.
        let has_media = unsafe {
            GetVolumeInformationW(
                root_wide.as_ptr(),
                label.as_mut_ptr(),
                label.len() as u32,
                &mut serial,
                &mut max_component,
                &mut flags,
                file_system.as_mut_ptr(),
                file_system.len() as u32,
            )
        } != 0;

        if !has_media {
            // No media, or a volume we cannot query: not a usable target.
            continue;
        }

        let mut free_available: u64 = 0;
        let mut total: u64 = 0;
        let mut total_free: u64 = 0;
        // SAFETY: all three out-parameters are valid `u64`s.
        let sized = unsafe {
            GetDiskFreeSpaceExW(
                root_wide.as_ptr(),
                &mut free_available,
                &mut total,
                &mut total_free,
            )
        } != 0;

        let probed = probe_storage(&format!("\\\\.\\{letter}:"));
        // Read the number out before `probed` is handed to `merge_probe`: the
        // tuple is not `Copy`, and this is the one field of it the row needs on
        // its own.
        let physical = probed.2;
        let disk = find_disk(disks, physical);
        let (model, bus, media, disk_bytes) = merge_probe(probed, disk);

        drives.push(DriveInfo {
            letter,
            root: root.clone(),
            label: from_wide_string(&label),
            file_system: from_wide_string(&file_system),
            model,
            physical_disk: physical,
            total_bytes: if sized { total } else { 0 },
            free_bytes: if sized { free_available } else { 0 },
            bus,
            drive_type,
            media,
            disk_bytes,
        });
    }

    drives
}

/// Folds the volume's own answer together with the disk's.
///
/// The disk wins wherever it has something to say, because it is describing the
/// object the rest of the program acts on — the same number the capacity rule
/// measures and the partition step rewrites. The volume's answer is the
/// fallback, for the machines where the deeper probe is refused.
///
/// Takes the tuple [`probe_storage`] returns rather than a struct so the two
/// stay in step by type: `(model, bus, physical disk)`.
fn merge_probe(
    volume: (String, BusType, i32),
    disk: Option<&PhysicalDisk>,
) -> (String, BusType, MediaType, u64) {
    let (volume_model, volume_bus, _) = volume;

    // An empty name is a refusal, not a name; so is a bus of `Unknown`.
    let model = match disk.map(PhysicalDisk::display_model) {
        Some(model) if !model.is_empty() => model,
        _ => volume_model,
    };
    let bus = match disk.map(|disk| disk.bus) {
        Some(bus) if bus != BusType::Unknown => bus,
        _ => volume_bus,
    };

    (
        model,
        bus,
        disk.map(|disk| disk.media).unwrap_or(MediaType::Unknown),
        disk.map(|disk| disk.bytes).unwrap_or(0),
    )
}

/// Whether a bare disk is the shape the picker considers when "show all" is on.
///
/// Shared with [`DriveInfo::accept`]'s permissive branch, because the question
/// is the same one: a USB enclosure holding an SSD, or a card reader, is a
/// candidate; an internal NVMe drive is not.
fn looks_portable(disk: &PhysicalDisk) -> bool {
    disk.bus == BusType::Usb || disk.removable
}

/// The attached disk with this number, when the volume's extent map named one.
///
/// `-1` means the volume could not say which disk it is on, and there is no
/// honest way to guess: the number is the thing that was missing.
fn find_disk(disks: &[PhysicalDisk], number: i32) -> Option<&PhysicalDisk> {
    if number < 0 {
        return None;
    }
    disks.iter().find(|disk| disk.number == number as u32)
}

/// Attached disks that carry a U-disk-shaped drive but no mounted volume.
///
/// A volume walk can only see volumes, so a drive in this state is invisible to
/// [`enumerate`] and to the picker underneath it. It is not an exotic state: a
/// drive lands here when its partition table is unreadable or has been cleared,
/// which is exactly the drive a user most often wants to repartition and the
/// one the tool currently cannot be told about.
///
/// The list is filtered to the disks [`DriveInfo::accept`] would consider — USB
/// or removable — so it never proposes an internal or system drive as a
/// candidate. It is also deliberately conservative in the other direction:
///
/// * a volume that exists but that [`enumerate`] skipped (no media, not
///   mountable, a file system Windows rejects) counts as unmounted here, and
///   for a drive in that state "unmounted" is the right description;
/// * a volume whose extent query failed also counts as unmounted, which is the
///   one false positive, and it can only happen on a drive whose own
///   `IOCTL_STORAGE_GET_DEVICE_NUMBER` declined as well.
///
/// Nothing in the picker offers these yet — a letterless drive cannot supply
/// the volume root a `Create` job writes into — so this reports rather than
/// proposes.
pub fn unmounted() -> Vec<PhysicalDisk> {
    let disks = disk::disks();
    let mounted: Vec<u32> = enumerate_on(&disks)
        .into_iter()
        .filter_map(|drive| (drive.physical_disk >= 0).then_some(drive.physical_disk as u32))
        .collect();

    disks
        .into_iter()
        .filter(|disk| !mounted.contains(&disk.number))
        .filter(looks_portable)
        .collect()
}

/// Splits a Win32 `MULTI_SZ` buffer into its strings.
fn split_multi_string(buffer: &[u16]) -> Vec<String> {
    let mut values = Vec::new();
    let mut start = 0usize;

    for (index, unit) in buffer.iter().enumerate() {
        if *unit == 0 {
            if index == start {
                break; // Doubled NUL terminates the list.
            }
            values.push(from_wide_string(&buffer[start..index]));
            start = index + 1;
        }
    }

    values
}

/// Reads the hardware model, bus type and physical disk number of a volume.
///
/// A failure here is not fatal: the UI falls back to the volume label, and the
/// partition step refuses to run when the disk number is unknown.
fn probe_storage(device_path: &str) -> (String, BusType, i32) {
    let wide = to_wide(device_path);
    // SAFETY: `wide` is a NUL terminated UTF-16 buffer.
    let handle = unsafe {
        CreateFileW(
            wide.as_ptr(),
            // Query-only access keeps this working on media Windows cannot
            // mount, which is exactly the case after a failed format.
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null_mut(),
            OPEN_EXISTING,
            0,
            std::ptr::null_mut(),
        )
    };

    if handle.is_null() || handle as isize == INVALID_HANDLE_VALUE {
        return (String::new(), BusType::Unknown, -1);
    }

    let descriptor = query_descriptor(handle);
    let physical = query_physical_disk(handle);

    // SAFETY: `handle` was opened above and is closed exactly once here.
    unsafe {
        CloseHandle(handle);
    }

    let (model, bus) = descriptor.unwrap_or((String::new(), BusType::Unknown));
    (model, bus, physical)
}

/// `IOCTL_STORAGE_QUERY_PROPERTY` with `StorageDeviceProperty`.
fn query_descriptor(handle: *mut core::ffi::c_void) -> Option<(String, BusType)> {
    let mut query = [0u8; 12];
    query[0..4].copy_from_slice(&STORAGE_DEVICE_PROPERTY.to_le_bytes());
    query[4..8].copy_from_slice(&PROPERTY_STANDARD_QUERY.to_le_bytes());

    let mut output = vec![0u8; 1024];
    let mut returned: u32 = 0;
    // SAFETY: the in and out buffers are valid for the lengths passed.
    let ok = unsafe {
        DeviceIoControl(
            handle,
            IOCTL_STORAGE_QUERY_PROPERTY,
            query.as_mut_ptr() as *mut core::ffi::c_void,
            query.len() as u32,
            output.as_mut_ptr() as *mut core::ffi::c_void,
            output.len() as u32,
            &mut returned,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 || returned < 36 {
        return None;
    }

    let bus = BusType::from_raw(read_u32(&output, 28).unwrap_or(0));
    let vendor = read_ansi(&output, read_u32(&output, 12).unwrap_or(0));
    let product = read_ansi(&output, read_u32(&output, 16).unwrap_or(0));

    Some((compose_model(&vendor, &product), bus))
}

/// `IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS` — which physical disk backs this
/// volume.
fn query_physical_disk(handle: *mut core::ffi::c_void) -> i32 {
    let mut output = vec![0u8; 1024];
    let mut returned: u32 = 0;
    // SAFETY: no input buffer is required for this control code.
    let ok = unsafe {
        DeviceIoControl(
            handle,
            IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS,
            std::ptr::null_mut(),
            0,
            output.as_mut_ptr() as *mut core::ffi::c_void,
            output.len() as u32,
            &mut returned,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 || returned < 8 {
        return -1;
    }

    let count = read_u32(&output, 0).unwrap_or(0);
    if count == 0 {
        return -1;
    }

    // `DISK_EXTENT` is 24 bytes: u32 disk number, 4 bytes of padding, then two
    // `i64`s.
    read_u32(&output, 8).map(|value| value as i32).unwrap_or(-1)
}

fn read_u32(buffer: &[u8], offset: usize) -> Option<u32> {
    let slice = buffer.get(offset..offset + 4)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

/// Reads a NUL terminated ANSI string that is addressed by an offset from the
/// start of the same buffer, as the storage descriptor does.
fn read_ansi(buffer: &[u8], offset: u32) -> String {
    if offset == 0 {
        return String::new();
    }
    let start = offset as usize;
    if start >= buffer.len() {
        return String::new();
    }
    let end = buffer[start..]
        .iter()
        .position(|byte| *byte == 0)
        .map(|position| start + position)
        .unwrap_or(buffer.len());
    String::from_utf8_lossy(&buffer[start..end]).trim().to_string()
}

/// Kept for callers that need to open a volume for reading later on.
pub fn open_for_read(device_path: &str) -> Option<*mut core::ffi::c_void> {
    let wide = to_wide(device_path);
    // SAFETY: `wide` is a NUL terminated UTF-16 buffer.
    let handle = unsafe {
        CreateFileW(
            wide.as_ptr(),
            GENERIC_READ,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null_mut(),
            OPEN_EXISTING,
            0,
            std::ptr::null_mut(),
        )
    };
    if handle.is_null() || handle as isize == INVALID_HANDLE_VALUE {
        None
    } else {
        Some(handle)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drive(letter: char, bytes: u64, bus: BusType, drive_type: u32) -> DriveInfo {
        DriveInfo {
            letter,
            root: format!("{letter}:\\"),
            label: "PanDaPE-USB".to_string(),
            file_system: "exFAT".to_string(),
            model: "金士顿 DTX".to_string(),
            physical_disk: 1,
            total_bytes: bytes,
            free_bytes: bytes / 2,
            bus,
            drive_type,
            // 0 means "the disk would not answer", which is the state every
            // test that predates the disk layer was written against.
            media: MediaType::Unknown,
            disk_bytes: 0,
        }
    }

    /// A disk as [`crate::disk::probe`] would report it.
    fn physical(number: u32, bytes: u64, bus: BusType, media: MediaType, removable: bool) -> PhysicalDisk {
        PhysicalDisk {
            number,
            bytes,
            vendor: "Kingston".to_string(),
            model: "DTX".to_string(),
            bus,
            media,
            removable,
            path: format!(r"\\?\usb#disk{number}"),
        }
    }

    #[test]
    fn human_sizes_read_like_the_interface() {
        assert_eq!(human_size(0), "0 B");
        assert_eq!(human_size(512), "512 B");
        assert_eq!(human_size(2048), "2 KB");
        assert_eq!(human_size(5 * 1024 * 1024), "5 MB");
        assert_eq!(human_size(32 * 1024 * 1024 * 1024), "32 GB");
        // Below 10 GB one decimal is kept, above it is dropped.
        assert_eq!(human_size(4 * 1024 * 1024 * 1024), "4.0 GB");
        assert_eq!(human_size(2_147_483_648), "2.0 GB");
    }

    #[test]
    fn the_separator_never_starts_a_line() {
        let meta = drive('E', 32 * 1024 * 1024 * 1024, BusType::Usb, DRIVE_REMOVABLE).meta_text();
        // The design requires U+00A0 before every middle dot so that a wrapped
        // meta line can never begin with a bare `·`.
        for (index, _) in meta.match_indices('·') {
            let before = meta[..index].chars().next_back();
            assert_eq!(before, Some('\u{00A0}'), "separator not glued in {meta}");
        }
    }

    #[test]
    fn display_names_include_the_letter() {
        let info = drive('E', 32 * 1024 * 1024 * 1024, BusType::Usb, DRIVE_REMOVABLE);
        assert_eq!(info.display_name(), "金士顿 DTX (E:)");
        assert_eq!(info.letter_text(), "E:");
        assert_eq!(info.device_path(), r"\\.\E:");
        assert_eq!(info.capacity_text(), "32 GB");
    }

    #[test]
    fn an_unknown_model_still_produces_a_name() {
        let mut info = drive('F', 8 * 1024 * 1024 * 1024, BusType::Unknown, DRIVE_REMOVABLE);
        info.model = String::new();
        assert_eq!(info.display_name(), "可移动设备 (F:)");
    }

    #[test]
    fn the_safe_default_hides_large_or_fixed_disks() {
        let stick = drive('E', 32 * 1024 * 1024 * 1024, BusType::Usb, DRIVE_REMOVABLE);
        let huge_stick = drive('F', 512 * 1024 * 1024 * 1024, BusType::Usb, DRIVE_REMOVABLE);
        let usb_ssd = drive('G', 1024 * 1024 * 1024 * 1024, BusType::Usb, DRIVE_FIXED);
        let internal = drive('C', 512 * 1024 * 1024 * 1024, BusType::Nvme, DRIVE_FIXED);

        assert!(stick.accept(false), "a normal stick is always offered");
        assert!(!huge_stick.accept(false), "over 256 GB is hidden by default");
        assert!(!usb_ssd.accept(false), "fixed disks are hidden by default");
        assert!(!internal.accept(false), "internal disks are never offered");

        assert!(stick.accept(true));
        assert!(huge_stick.accept(true), "show-all reveals big removable media");
        assert!(usb_ssd.accept(true), "show-all reveals USB-attached SSDs");
        assert!(
            !internal.accept(true),
            "an NVMe system disk is still excluded"
        );
    }

    #[test]
    fn exactly_256_gb_is_still_offered() {
        let borderline = drive('E', DEFAULT_CAPACITY_LIMIT, BusType::Usb, DRIVE_REMOVABLE);
        assert!(borderline.accept(false));
        let over = drive('E', DEFAULT_CAPACITY_LIMIT + 1, BusType::Usb, DRIVE_REMOVABLE);
        assert!(!over.accept(false));
    }

    #[test]
    fn the_capacity_limit_is_measured_on_the_drive_not_the_partition() {
        // A 512 GB drive holding one 200 GB partition. The volume is under the
        // limit and the drive is not; the drive is what is being offered.
        let mut split = drive('E', 200 * 1024 * 1024 * 1024, BusType::Usb, DRIVE_REMOVABLE);
        split.disk_bytes = 512 * 1024 * 1024 * 1024;
        assert!(!split.accept(false), "the drive is over the limit");
        assert!(split.accept(true), "show-all still reveals it");
        assert_eq!(split.whole_disk_bytes(), 512 * 1024 * 1024 * 1024);
        // What the row prints is still the volume's own size — that is the
        // space the user actually has.
        assert_eq!(split.capacity_text(), "200 GB");

        // With no disk answer there is nothing but the volume's number, which
        // is how this rule worked before the disk layer existed.
        let whole = drive('E', 512 * 1024 * 1024 * 1024, BusType::Usb, DRIVE_REMOVABLE);
        assert!(!whole.accept(false));
        assert_eq!(whole.whole_disk_bytes(), 512 * 1024 * 1024 * 1024);
    }

    #[test]
    fn the_disk_names_the_hardware_and_the_volume_is_only_the_fallback() {
        let attached = physical(1, 32 * 1024 * 1024 * 1024, BusType::Usb, MediaType::Usb, true);
        let (model, bus, media, bytes) = merge_probe(
            ("Generic Flash Disk".to_string(), BusType::Sata, 1),
            Some(&attached),
        );

        // The drive's own descriptor, localised the same way a volume's is.
        assert_eq!(model, "金士顿 DTX");
        // The volume said SATA, the drive says USB, and the drive is right.
        assert_eq!(bus, BusType::Usb);
        assert_eq!(media, MediaType::Usb);
        assert_eq!(bytes, 32 * 1024 * 1024 * 1024);
    }

    #[test]
    fn a_disk_that_declines_does_not_overwrite_what_the_volume_said() {
        // Nothing answered at all: every field falls back rather than blanking.
        // A driver that refuses must not leave the row worse than it was before
        // this layer existed.
        let (model, bus, media, bytes) =
            merge_probe(("Generic Flash Disk".to_string(), BusType::Usb, -1), None);
        assert_eq!(model, "Generic Flash Disk");
        assert_eq!(bus, BusType::Usb);
        assert_eq!(media, MediaType::Unknown);
        assert_eq!(bytes, 0);

        // An empty name is a refusal, not a name, and so is a bus of `Unknown`.
        // A disk that answered some of the questions must not blank the answers
        // it did not give.
        let mut silent = physical(1, 8 * 1024 * 1024 * 1024, BusType::Unknown, MediaType::Unknown, false);
        silent.vendor = String::new();
        silent.model = String::new();
        let (model, bus, media, bytes) = merge_probe(
            ("Generic Flash Disk".to_string(), BusType::Sd, 1),
            Some(&silent),
        );
        assert_eq!(model, "Generic Flash Disk", "the disk had no name to give");
        assert_eq!(bus, BusType::Sd, "the disk would not name its bus");
        assert_eq!(media, MediaType::Unknown);
        // The length is still the disk's — that much it did answer.
        assert_eq!(bytes, 8 * 1024 * 1024 * 1024);
    }

    #[test]
    fn a_disk_is_found_by_the_number_the_volume_reported() {
        let table = vec![
            physical(0, 512 * 1024 * 1024 * 1024, BusType::Nvme, MediaType::Ssd, false),
            physical(3, 32 * 1024 * 1024 * 1024, BusType::Usb, MediaType::Usb, true),
        ];

        assert_eq!(find_disk(&table, 3).map(|disk| disk.number), Some(3));
        assert!(find_disk(&table, 9).is_none(), "a number nobody reported");
        assert!(find_disk(&table, -1).is_none(), "a volume with no extent map");
    }

    #[test]
    fn a_bare_drive_is_only_a_candidate_when_it_looks_portable() {
        let stick = physical(3, 32 * 1024 * 1024 * 1024, BusType::Usb, MediaType::Usb, true);
        // A SATA card reader: removable, but on no USB bus.
        let reader = physical(2, 64 * 1024 * 1024 * 1024, BusType::Sata, MediaType::Unknown, true);
        // The system disk.
        let system = physical(0, 512 * 1024 * 1024 * 1024, BusType::Nvme, MediaType::Ssd, false);

        assert!(looks_portable(&stick));
        assert!(looks_portable(&reader));
        assert!(!looks_portable(&system), "an internal drive is never proposed");
    }

    #[test]
    fn models_are_composed_and_localised() {
        assert_eq!(compose_model("Kingston", "DTX"), "金士顿 DTX");
        assert_eq!(compose_model("SanDisk", "SanDisk Ultra"), "闪迪 Ultra");
        assert_eq!(compose_model("", "Generic Flash Disk"), "Generic Flash Disk");
        assert_eq!(compose_model("Netac", ""), "朗科");
        assert_eq!(compose_model("", ""), "");
        assert_eq!(compose_model("  ", "  "), "");
        // Whitespace inside the descriptor is collapsed.
        assert_eq!(compose_model("Kingston ", " DTX  32G"), "金士顿 DTX 32G");
    }

    #[test]
    fn unknown_vendors_pass_through_unchanged() {
        assert_eq!(compose_model("Acme", "Widget"), "Acme Widget");
    }

    #[test]
    fn multi_strings_are_split_on_nul() {
        let raw: Vec<u16> = "C:\\\0E:\\\0\0".encode_utf16().collect();
        assert_eq!(split_multi_string(&raw), vec!["C:\\", "E:\\"]);

        let single: Vec<u16> = "D:\\\0\0".encode_utf16().collect();
        assert_eq!(split_multi_string(&single), vec!["D:\\"]);

        assert!(split_multi_string(&[0, 0]).is_empty());
    }

    #[test]
    fn ansi_fields_in_the_descriptor_are_read_by_offset() {
        let mut buffer = vec![0u8; 64];
        buffer[20..28].copy_from_slice(b"Kingston");
        assert_eq!(read_ansi(&buffer, 20), "Kingston");
        // A zero offset means "not present".
        assert_eq!(read_ansi(&buffer, 0), "");
        // An offset past the end must not panic.
        assert_eq!(read_ansi(&buffer, 4096), "");
    }

    #[test]
    fn bus_types_map_to_the_documented_identifiers() {
        assert_eq!(BusType::from_raw(7), BusType::Usb);
        assert_eq!(BusType::from_raw(11), BusType::Sata);
        assert_eq!(BusType::from_raw(17), BusType::Nvme);
        assert_eq!(BusType::from_raw(99), BusType::Other);
        assert_eq!(BusType::Usb.label(), "USB");
        assert_eq!(BusType::Unknown.label(), "");
    }

    #[test]
    fn enumeration_completes_on_this_machine() {
        // The exact set depends on the host; this asserts the calls are wired
        // up correctly and that every entry is self-consistent.
        let drives = enumerate();
        for entry in &drives {
            assert!(entry.letter.is_ascii_alphabetic());
            assert!(entry.root.starts_with(entry.letter));
            assert!(entry.total_bytes >= entry.free_bytes);
            // When the disk layer answered, its number is the whole drive's and
            // so can never be smaller than the partition sitting on it. Zero is
            // the disk declining, which is a normal outcome on a machine that
            // will not open a raw disk at all.
            if entry.disk_bytes > 0 {
                assert!(
                    entry.disk_bytes >= entry.total_bytes,
                    "disk {} is smaller than the volume on it ({} < {})",
                    entry.letter,
                    entry.disk_bytes,
                    entry.total_bytes
                );
            }
        }
        // Listing with the filter must be a subset of the unfiltered list.
        let filtered = list(false);
        assert!(filtered.len() <= drives.len());

        // And the bare-disk list must be a list: every entry self-consistent,
        // none of them an internal drive the picker would never consider.
        for disk in unmounted() {
            assert!(
                disk.bus == BusType::Usb || disk.removable,
                "disk #{} is not a candidate shape",
                disk.number
            );
        }
    }
}
