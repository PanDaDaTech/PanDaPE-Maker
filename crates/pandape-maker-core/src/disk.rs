//! Physical disk probing.
//!
//! Where [`crate::device`] answers "which volumes can I make a U-disk from",
//! this answers "what physical drives are attached" — the layer underneath.
//! The two are separate because their subjects are: a volume has a letter and a
//! file system, a disk has a bus type, a vendor and a length. A disk can exist
//! with no volume on it at all, and a volume cannot exist without one under it.
//!
//! ## Where this comes from
//!
//! Ported from **FirTech/DiskProbe** (MIT), a Rust command-line tool that
//! enumerates Windows physical disks. Its approach replaced two things that
//! were being done worse here:
//!
//! * **Enumerating disk interfaces through SetupAPI** rather than walking
//!   `PhysicalDrive0..N`. A fixed range is a guess in both directions: it
//!   misses disks on a machine with more than N, and it spends most of its
//!   time opening paths that do not exist. `GUID_DEVINTERFACE_DISK` gives
//!   exactly the disks that are present, and their interface paths carry the
//!   device number, so nothing has to be guessed.
//! * **Asking the disk rather than the volume.** `IOCTL_DISK_GET_LENGTH_INFO`
//!   returns the drive's own capacity, which is not the same number as the
//!   volume's: a 32 GB stick with two partitions reports 32 GB here and 16 GB
//!   from either volume. The picker's "is this drive too big to be a stick"
//!   question is about the *disk*.
//!
//! The one deliberate departure from the original is the ATA IDENTIFY step in
//! [`smart_says_ssd`] — see its note.
//!
//! ## What it does not do
//!
//! It does not mount, format or write anything: every call is a query. No
//! handle is ever opened for writing, and [`probe`] asks for read access only
//! because one heuristic — the ATA IDENTIFY step in [`smart_says_ssd`] — needs
//! it, then settles for less when it is refused.
//!
//! That fallback is not a nicety. Reading a raw disk is a privileged operation,
//! so on an ordinary process `CreateFileW` against `\\.\PhysicalDrive0` fails
//! with `ERROR_ACCESS_DENIED` and a listing built on read access alone would
//! come back **empty** — on the very machine whose disks the caller wanted
//! described. Every other question here is a query that needs no access at all,
//! so the zero-access handle answers the number, the length, the descriptor and
//! the seek penalty, and the only thing lost is the SMART clause.
//!
//! Where even that fails, [`probe`] returns `None` rather than a row of zeroes,
//! and the caller falls back to what the volume said. That fallback is why the
//! module is safe to add to a listing path that has to keep working everywhere.
//!
//! ## Why no crate
//!
//! The obvious reading of "use DiskProbe" is to add it as a dependency, and it
//! cannot be one: the repository declares no `[lib]` target and no release on
//! crates.io, so there is no library to depend on — only an executable. Its
//! `windows` crate bindings are the other half of the problem: `pandape-maker-core` has
//! no third-party dependencies by design (see its `Cargo.toml`), which keeps
//! its import table small and auditable for Windows 7 (stable MSVC toolchain
//! plus YY-Thunks, never a Tier 3 target). So the calls are declared here by
//! hand, the way the rest of this crate declares them.

use crate::wide::{from_wide_string, to_wide};

/// Transport the device is attached by — the disk's answer, in
/// [`crate::device`]'s vocabulary.
use crate::device::BusType;

/// What kind of storage is behind the drive.
///
/// This is DiskProbe's classification, kept whole because its rules are the
/// interesting part: it is a *result*, not an identifier. A USB enclosure
/// holding an SSD reports `Usb`, because the bus is what a user can see and
/// what the drive letters depend on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaType {
    /// On the USB bus.
    Usb,
    /// Solid state: NVMe, no seek penalty, or an ATA drive that says so.
    Ssd,
    /// Spinning: the storage stack says a seek costs time.
    Hdd,
    /// Nothing could be established, which is common behind some drivers.
    Unknown,
}

impl MediaType {
    /// DiskProbe's priority order, in the order it applies them.
    ///
    /// `seek_penalty` is `None` when the device would not answer the query —
    /// which is not the same as "no penalty", and is why the two are separate
    /// arguments rather than a `bool`.
    pub fn detect(bus: BusType, seek_penalty: Option<bool>, smart_says_ssd: bool) -> MediaType {
        // 1. The bus wins. A USB stick is `Usb` whatever is inside it.
        if bus == BusType::Usb {
            return MediaType::Usb;
        }
        // 2. Any one of three positive signals is enough.
        if bus == BusType::Nvme || seek_penalty == Some(false) || smart_says_ssd {
            return MediaType::Ssd;
        }
        // 3. Only an explicit "seeks cost time" makes it a spinning disk.
        if seek_penalty == Some(true) {
            return MediaType::Hdd;
        }
        // 4. Everything else, including every device that declined to answer.
        MediaType::Unknown
    }

    pub fn label(self) -> &'static str {
        match self {
            MediaType::Usb => "USB",
            MediaType::Ssd => "SSD",
            MediaType::Hdd => "机械硬盘",
            MediaType::Unknown => "",
        }
    }
}

/// One physical drive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhysicalDisk {
    /// The Windows `PhysicalDrive` number — what partitioning addresses.
    pub number: u32,
    /// The drive's own capacity, from `IOCTL_DISK_GET_LENGTH_INFO`.
    pub bytes: u64,
    /// Vendor string, often empty on NVMe.
    pub vendor: String,
    /// Product string.
    pub model: String,
    pub bus: BusType,
    pub media: MediaType,
    /// `STORAGE_DEVICE_DESCRIPTOR.RemovableMedia`.
    ///
    /// Worth having beside the bus type because they disagree in both
    /// directions: a USB hard-disk enclosure is `Usb` but not removable, and a
    /// SATA card reader is removable but not `Usb`.
    pub removable: bool,
    /// The device interface path, for a caller that wants to open it again.
    pub path: String,
}

impl PhysicalDisk {
    /// `金士顿 DTX`, or the empty string when neither descriptor string came
    /// back.
    ///
    /// Composed the same way [`crate::device`] composes a volume's model, so a
    /// disk and the volume on it cannot name the same hardware differently.
    pub fn display_model(&self) -> String {
        crate::device::compose_model(&self.vendor, &self.model)
    }
}

// --- Win32 ------------------------------------------------------------------

/// `GUID_DEVINTERFACE_DISK`, `{53F56307-B6BF-11D0-94F2-00A0C91EFB8B}`.
///
/// Written as bytes rather than as a struct with a `u32`/`u16`/`u16` head, so
/// the layout is the same on both architectures: `GUID`'s first three members
/// are native-endian and its last eight are a byte array, which is exactly the
/// shape below on a little-endian machine and one field order away from wrong
/// on any other.
#[repr(C)]
#[derive(Clone, Copy)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

const GUID_DEVINTERFACE_DISK: Guid = Guid {
    data1: 0x53F5_6307,
    data2: 0xB6BF,
    data3: 0x11D0,
    data4: [0x94, 0xF2, 0x00, 0xA0, 0xC9, 0x1E, 0xFB, 0x8B],
};

/// `DIGCF_PRESENT | DIGCF_DEVICEINTERFACE`.
const DIGCF_PRESENT: u32 = 0x0000_0002;
const DIGCF_DEVICEINTERFACE: u32 = 0x0000_0010;

/// `ERROR_INSUFFICIENT_BUFFER` — the expected answer to the first
/// `SetupDiGetDeviceInterfaceDetailW`, which is asked only for the size.
const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
/// `ERROR_NO_MORE_ITEMS` — how the interface enumeration terminates.
const ERROR_NO_MORE_ITEMS: u32 = 259;

/// `IOCTL_STORAGE_GET_DEVICE_NUMBER`.
const IOCTL_STORAGE_GET_DEVICE_NUMBER: u32 = 0x002D_1080;
/// `IOCTL_DISK_GET_LENGTH_INFO`.
///
/// Declared `FILE_READ_ACCESS`, and the storage stack enforces it: on a handle
/// opened with no access the call is refused outright. [`geometry_length`] is
/// the door that opens anyway.
const IOCTL_DISK_GET_LENGTH_INFO: u32 = 0x0007_405C;
/// `IOCTL_DISK_GET_DRIVE_GEOMETRY_EX` — the drive's geometry and total size.
const IOCTL_DISK_GET_DRIVE_GEOMETRY_EX: u32 = 0x0007_00A0;
/// `IOCTL_STORAGE_QUERY_PROPERTY`.
const IOCTL_STORAGE_QUERY_PROPERTY: u32 = 0x002D_1400;
/// `IOCTL_SMART_RCV_DRIVE_DATA`, the legacy SMART passthrough.
const SMART_RCV_DRIVE_DATA: u32 = 0x0007_C088;

/// `StorageDeviceProperty`.
const STORAGE_DEVICE_PROPERTY: u32 = 0;
/// `StorageDeviceSeekPenaltyProperty`.
const STORAGE_DEVICE_SEEK_PENALTY_PROPERTY: u32 = 7;
/// `PropertyStandardQuery`.
const PROPERTY_STANDARD_QUERY: u32 = 0;

const GENERIC_READ: u32 = 0x8000_0000;
const FILE_SHARE_READ: u32 = 0x0000_0001;
const FILE_SHARE_WRITE: u32 = 0x0000_0002;
const OPEN_EXISTING: u32 = 3;
const INVALID_HANDLE_VALUE: isize = -1;

/// Largest descriptor the storage driver may return — DiskProbe's 1024.
const DESCRIPTOR_BUFFER: usize = 1024;

/// Offset of `DISK_GEOMETRY_EX.DiskSize`.
///
/// `DISK_GEOMETRY_EX` starts with a `DISK_GEOMETRY`, which is a `LARGE_INTEGER`
/// cylinder count, a `MEDIA_TYPE`, and three `DWORD`s: 24 bytes. `DiskSize`
/// follows it. Reading from any earlier offset picks up the cylinder count,
/// which is a different number of the same order of magnitude — the kind of
/// wrong answer that survives a glance.
const GEOMETRY_SIZE_OFFSET: usize = 24;

/// `DISK_GEOMETRY_EX` is 24 bytes of geometry, then the size, then the
/// partition information. 64 is room for all of it and then some.
const GEOMETRY_BUFFER: usize = 64;

/// `SP_DEVICE_INTERFACE_DATA`.
///
/// `#[repr(C)]` is load-bearing: the struct's whole purpose is to be handed to
/// SetupAPI as a blob, and `reserved` is a `ULONG_PTR`, which is what makes
/// this 32 bytes on x64 and 28 on x86. A Rust layout that reordered the fields
/// would still compile and would silently hand the API garbage.
#[repr(C)]
struct DeviceInterfaceData {
    cb_size: u32,
    interface_class_guid: Guid,
    flags: u32,
    reserved: usize,
}

/// `STORAGE_DEVICE_NUMBER`.
#[repr(C)]
#[derive(Default)]
struct StorageDeviceNumber {
    device_type: u32,
    device_number: u32,
    partition_number: u32,
}

/// `GET_LENGTH_INFORMATION`.
#[repr(C)]
#[derive(Default)]
struct GetLengthInformation {
    length: i64,
}

/// `DEVICE_SEEK_PENALTY_DESCRIPTOR`.
#[repr(C)]
#[derive(Default)]
struct DeviceSeekPenaltyDescriptor {
    version: u32,
    size: u32,
    incurs_seek_penalty: u8,
}

#[link(name = "setupapi")]
extern "system" {
    fn SetupDiGetClassDevsW(
        class_guid: *const Guid,
        enumerator: *const u16,
        parent: *mut core::ffi::c_void,
        flags: u32,
    ) -> *mut core::ffi::c_void;
    fn SetupDiEnumDeviceInterfaces(
        device_info: *mut core::ffi::c_void,
        dev_info: *mut core::ffi::c_void,
        interface_class_guid: *const Guid,
        member_index: u32,
        interface_data: *mut DeviceInterfaceData,
    ) -> i32;
    fn SetupDiGetDeviceInterfaceDetailW(
        device_info: *mut core::ffi::c_void,
        interface_data: *const DeviceInterfaceData,
        detail: *mut core::ffi::c_void,
        detail_size: u32,
        required_size: *mut u32,
        device_info_data: *mut core::ffi::c_void,
    ) -> i32;
    fn SetupDiDestroyDeviceInfoList(device_info: *mut core::ffi::c_void) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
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

// --- enumeration ------------------------------------------------------------

/// Every disk interface the machine is currently presenting.
///
/// The paths are `\\?\scsi#disk#…` style device interface paths, which is what
/// the disk handles are opened on — not `\\.\PhysicalDriveN`.
pub fn device_paths() -> Vec<Vec<u16>> {
    // SAFETY: `GUID_DEVINTERFACE_DISK` is a valid GUID constant, the enumerator
    // and parent arguments are null by contract (a `NULL` enumerator means "let
    // SetupAPI pick the class's own"), and the flags are the two documented
    // bits. The handle is closed through `DeviceInfoSet` on every path out.
    let device_info = unsafe {
        SetupDiGetClassDevsW(
            &GUID_DEVINTERFACE_DISK,
            core::ptr::null(),
            core::ptr::null_mut(),
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        )
    };

    if device_info.is_null() || device_info as isize == INVALID_HANDLE_VALUE {
        return Vec::new();
    }

    let guard = DeviceInfoSet(device_info);
    let mut paths = Vec::new();
    let mut index: u32 = 0;

    loop {
        // SAFETY: the `cbSize` field is the one thing SetupAPI insists on
        // before it will write to this struct, and it is set from the type.
        let mut interface_data = DeviceInterfaceData {
            cb_size: core::mem::size_of::<DeviceInterfaceData>() as u32,
            interface_class_guid: GUID_DEVINTERFACE_DISK,
            flags: 0,
            reserved: 0,
        };

        // SAFETY: every pointer is either the live device-info handle or a
        // valid local, and the index simply runs until the API says stop.
        let ok = unsafe {
            SetupDiEnumDeviceInterfaces(
                guard.0,
                core::ptr::null_mut(),
                &GUID_DEVINTERFACE_DISK,
                index,
                &mut interface_data,
            )
        };

        if ok == 0 {
            // `ERROR_NO_MORE_ITEMS` is the end of the list. Any other error is
            // also the end of the list as far as this walk is concerned: a
            // device that will not describe itself is one we cannot open, and
            // stopping is better than spinning on the same index.
            let _ = ERROR_NO_MORE_ITEMS;
            break;
        }

        if let Some(path) = interface_path(guard.0, &interface_data) {
            paths.push(path);
        }

        index += 1;
    }

    paths
}

/// Closes the device information set however the walk above ends.
struct DeviceInfoSet(*mut core::ffi::c_void);

impl Drop for DeviceInfoSet {
    fn drop(&mut self) {
        // SAFETY: this is the handle `SetupDiGetClassDevsW` returned, and it is
        // dropped exactly once.
        unsafe {
            SetupDiDestroyDeviceInfoList(self.0);
        }
    }
}

/// The `\\?\…` path behind one interface, in two calls.
///
/// The first call is expected to fail with `ERROR_INSUFFICIENT_BUFFER`: it is
/// how the API reports the size the caller should have asked for. That is not
/// an error path, it is the documented two-step.
fn interface_path(
    device_info: *mut core::ffi::c_void,
    interface_data: &DeviceInterfaceData,
) -> Option<Vec<u16>> {
    let mut required: u32 = 0;

    // SAFETY: a null detail buffer with a zero size is the size query, and
    // `required` is a valid out-parameter.
    let ok = unsafe {
        SetupDiGetDeviceInterfaceDetailW(
            device_info,
            interface_data,
            core::ptr::null_mut(),
            0,
            &mut required,
            core::ptr::null_mut(),
        )
    };

    if ok != 0 || required == 0 {
        return None;
    }
    let _ = ERROR_INSUFFICIENT_BUFFER;

    // The detail buffer is a `u16` array with the path at offset 2 *words*:
    // a `u32` `cbSize` followed by `WCHAR DevicePath[]`, which is where the
    // hand-written layout earns its keep — the struct's own `sizeof` is 8 on
    // x64 (padded) while the path still begins at byte 4.
    let words = (required as usize).div_ceil(2);
    let mut buffer = vec![0u16; words];
    // `cbSize` is the size of the *struct*, not of the buffer: 8 on x64 and 6
    // on x86, and getting it wrong is the classic way this call fails.
    let header: u32 = if cfg!(target_pointer_width = "64") { 8 } else { 6 };

    // Written a byte at a time: a `u16` slice is only guaranteed to be
    // two-byte aligned, so casting it to `*mut u32` would be undefined
    // behaviour however well it happens to work.
    let head = header.to_le_bytes();
    {
        let bytes = buffer.as_mut_ptr().cast::<u8>();
        for (offset, byte) in head.iter().enumerate() {
            // SAFETY: the buffer is `words` `u16`s long — at least four bytes
            // for any path the API just told us it has — and byte writes carry
            // no alignment requirement.
            unsafe {
                bytes.add(offset).write(*byte);
            }
        }
    }

    // SAFETY: the buffer is at least `required` bytes long by construction, and
    // this is the call the size query was for.
    let ok = unsafe {
        SetupDiGetDeviceInterfaceDetailW(
            device_info,
            interface_data,
            buffer.as_mut_ptr().cast::<core::ffi::c_void>(),
            required,
            core::ptr::null_mut(),
            core::ptr::null_mut(),
        )
    };

    if ok == 0 {
        return None;
    }

    // Offset 2 words is where `DevicePath` starts; the buffer's tail is the
    // NUL-terminated path.
    let path = from_wide_string(&buffer[2..]);
    if path.is_empty() {
        return None;
    }

    Some(to_wide(&path))
}

// --- probing ----------------------------------------------------------------

/// Every attached disk, probed.
///
/// A disk whose handle cannot be opened is left out rather than reported with
/// zeroed fields: the point of this list is to say what the machine has, and a
/// row that cannot be opened cannot be asked anything — including how big it is.
pub fn disks() -> Vec<PhysicalDisk> {
    device_paths().into_iter().filter_map(|path| probe(&path)).collect()
}

/// One disk, or `None` when it could not be opened or answered.
pub fn probe(path: &[u16]) -> Option<PhysicalDisk> {
    let handle = open(path)?;
    let guard = DiskHandle(handle);

    // The number is not optional: without it the disk cannot be addressed, and
    // it is also what links a volume to this row.
    let number = device_number(guard.0)?;

    // SAFETY: `guard.0` is the open disk handle closed by the guard's `Drop`.
    let bytes = unsafe { disk_length(guard.0) }.unwrap_or(0);
    let descriptor = unsafe { storage_descriptor(guard.0) }.unwrap_or_default();
    let seek_penalty = unsafe { seek_penalty(guard.0) };
    let smart_ssd = unsafe { smart_says_ssd(guard.0) };

    Some(PhysicalDisk {
        number,
        bytes,
        vendor: descriptor.vendor,
        model: descriptor.model,
        bus: descriptor.bus,
        media: MediaType::detect(descriptor.bus, seek_penalty, smart_ssd),
        removable: descriptor.removable,
        path: from_wide_string(path),
    })
}

/// Opens a disk, asking for read access and settling for query-only.
///
/// The two are not interchangeable, and the difference is not cosmetic:
///
/// * `GENERIC_READ` is what `SMART_RCV_DRIVE_DATA` needs, and it is a
///   privileged request — an ordinary process is refused a raw disk outright
///   with `ERROR_ACCESS_DENIED`;
/// * zero access is granted to anybody, and still answers every *query* this
///   module makes: the device number, the geometry, the descriptor and the seek
///   penalty.
///
/// So the generous request is made first and the one that always works second.
/// Getting the second one costs exactly one heuristic — the ATA IDENTIFY clause
/// in [`smart_says_ssd`] — and getting neither would mean reporting no disks at
/// all, which is the one outcome that makes this module pointless.
fn open(path: &[u16]) -> Option<*mut core::ffi::c_void> {
    for access in [GENERIC_READ, 0] {
        // SAFETY: `path` is a NUL-terminated UTF-16 buffer from SetupAPI.
        // Sharing both ways is what keeps this from failing while another
        // program holds the disk.
        let handle = unsafe {
            CreateFileW(
                path.as_ptr(),
                access,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                core::ptr::null_mut(),
                OPEN_EXISTING,
                0,
                core::ptr::null_mut(),
            )
        };

        if !handle.is_null() && handle as isize != INVALID_HANDLE_VALUE {
            return Some(handle);
        }
    }

    None
}

/// Closes the disk handle on every path out of [`probe`].
struct DiskHandle(*mut core::ffi::c_void);

impl Drop for DiskHandle {
    fn drop(&mut self) {
        // SAFETY: the handle was opened by `CreateFileW` above and never
        // duplicated, and this runs once.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

/// `IOCTL_STORAGE_GET_DEVICE_NUMBER` — the disk number, from the disk itself.
///
/// Unlike [`crate::device`]'s volume-level lookup, this asks the disk handle
/// directly, so it works for a disk that has no mounted volume at all.
///
/// # Safety
///
/// `handle` must be an open disk handle. The call only fills `number`, but it
/// is a kernel round-trip on a raw handle, which is why [`ioctl`] is `unsafe`.
fn device_number(handle: *mut core::ffi::c_void) -> Option<u32> {
    let mut number = StorageDeviceNumber::default();
    // SAFETY: `handle` came from `open` below, `number` is a live local of the
    // exact struct the control code fills, and `as_bytes_mut` reborrows it for
    // the duration of the call.
    let returned =
        unsafe { ioctl(handle, IOCTL_STORAGE_GET_DEVICE_NUMBER, &[], as_bytes_mut(&mut number)) }?;

    if returned < core::mem::size_of::<StorageDeviceNumber>() as u32 {
        return None;
    }

    Some(number.device_number)
}

/// `IOCTL_DISK_GET_LENGTH_INFO`, or the geometry query when that is refused.
///
/// # Safety
///
/// `handle` must be an open disk handle. The call is a query, but it is on the
/// raw handle rather than on a Rust-owned resource, which is what makes this
/// `unsafe` rather than merely fallible.
unsafe fn disk_length(handle: *mut core::ffi::c_void) -> Option<u64> {
    let mut length = GetLengthInformation::default();
    if let Some(returned) =
        ioctl(handle, IOCTL_DISK_GET_LENGTH_INFO, &[], as_bytes_mut(&mut length))
    {
        if returned >= core::mem::size_of::<GetLengthInformation>() as u32 {
            return u64::try_from(length.length).ok();
        }
    }

    geometry_length(handle)
}

/// The drive's own size, from `IOCTL_DISK_GET_DRIVE_GEOMETRY_EX`.
///
/// This is not a lesser answer to a lesser question: `DiskSize` is the drive's
/// total size by definition, and it is the same number
/// `IOCTL_DISK_GET_LENGTH_INFO` reports for a whole disk rather than a
/// partition. It exists as a fallback because the length query is declared
/// `FILE_READ_ACCESS` and can simply be refused, while the geometry query is
/// answered to a handle with no access at all.
///
/// # Safety
///
/// See [`disk_length`].
unsafe fn geometry_length(handle: *mut core::ffi::c_void) -> Option<u64> {
    let mut output = vec![0u8; GEOMETRY_BUFFER];
    let returned = ioctl(handle, IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, &[], &mut output)?;

    geometry_size(&output, returned)
}

/// Reads `DiskSize` out of a `DISK_GEOMETRY_EX` buffer.
///
/// Split from the call so the offset — the one part of this that can be wrong
/// without anything failing — is testable against a buffer written by hand.
fn geometry_size(output: &[u8], returned: u32) -> Option<u64> {
    if returned < (GEOMETRY_SIZE_OFFSET + 8) as u32 || output.len() < GEOMETRY_SIZE_OFFSET + 8 {
        return None;
    }

    let mut bytes = [0u8; 8];
    bytes.copy_from_slice(&output[GEOMETRY_SIZE_OFFSET..GEOMETRY_SIZE_OFFSET + 8]);
    let size = u64::from_le_bytes(bytes);

    // A drive that reports no size did not answer; zero is also what an
    // all-zero buffer decodes to, and passing that on as a capacity would say
    // "this drive holds nothing".
    (size > 0).then_some(size)
}

/// The vendor, product, bus type and removable flag, parsed out of
/// `STORAGE_DEVICE_DESCRIPTOR`.
#[derive(Default)]
struct Descriptor {
    vendor: String,
    model: String,
    bus: BusType,
    removable: bool,
}

/// `IOCTL_STORAGE_QUERY_PROPERTY` with `StorageDeviceProperty`.
///
/// # Safety
///
/// See [`disk_length`].
unsafe fn storage_descriptor(handle: *mut core::ffi::c_void) -> Option<Descriptor> {
    let mut output = vec![0u8; DESCRIPTOR_BUFFER];
    let returned = ioctl(
        handle,
        IOCTL_STORAGE_QUERY_PROPERTY,
        &property_query(STORAGE_DEVICE_PROPERTY),
        &mut output,
    )? as usize;

    let output = &output[..returned.min(DESCRIPTOR_BUFFER)];

    // `STORAGE_DEVICE_DESCRIPTOR` is a fixed 36-byte head followed by the
    // strings it addresses by offset. Offsets rather than a struct: the strings
    // move around inside the same buffer, so the head is the only part whose
    // layout matters, and reading it by hand keeps the field offsets visible at
    // the place they are used.
    if output.len() < 36 {
        return None;
    }

    let vendor = ansi_at(output, u32_at(output, 12).unwrap_or(0));
    let product = ansi_at(output, u32_at(output, 16).unwrap_or(0));
    let bus = BusType::from_raw(u32_at(output, 28).unwrap_or(0));
    // `RemovableMedia` is a `BOOLEAN` at offset 10, not a `BOOL`: one byte.
    let removable = output.get(10).is_some_and(|value| *value != 0);

    Some(Descriptor {
        vendor,
        model: product,
        bus,
        removable,
    })
}

/// `IOCTL_STORAGE_QUERY_PROPERTY` with `StorageDeviceSeekPenaltyProperty`.
///
/// `None` means the device would not answer — common behind drivers that do not
/// implement it — and is deliberately not folded into `Some(false)`.
///
/// # Safety
///
/// See [`disk_length`].
unsafe fn seek_penalty(handle: *mut core::ffi::c_void) -> Option<bool> {
    let mut descriptor = DeviceSeekPenaltyDescriptor::default();
    let returned = ioctl(
        handle,
        IOCTL_STORAGE_QUERY_PROPERTY,
        &property_query(STORAGE_DEVICE_SEEK_PENALTY_PROPERTY),
        as_bytes_mut(&mut descriptor),
    )?;

    if returned < core::mem::size_of::<DeviceSeekPenaltyDescriptor>() as u32 {
        return None;
    }

    Some(descriptor.incurs_seek_penalty != 0)
}

/// `STORAGE_PROPERTY_QUERY`.
///
/// A `u32` property, a `u32` query type, then a one-byte array the compiler
/// pads to twelve. Spelled as a byte buffer rather than as a struct with a
/// `[u8; 1]` member, because the padding is the point: the driver reads twelve
/// bytes and a six-byte struct would be overread.
fn property_query(property: u32) -> Vec<u8> {
    let mut query = vec![0u8; 12];
    query[0..4].copy_from_slice(&property.to_le_bytes());
    query[4..8].copy_from_slice(&PROPERTY_STANDARD_QUERY.to_le_bytes());
    query
}

/// `SMART_RCV_DRIVE_DATA` with an ATA IDENTIFY, returning whether the answer
/// says the drive has no rotating media.
///
/// ## The one deliberate deviation from DiskProbe
///
/// The original writes `0xEC` into byte **10** of its 36-byte input buffer.
/// `SENDCMDINPARAMS` begins with `IDEREGS`, whose `bCommandRegister` is byte
/// **6** — `bFeaturesRegister`, `bSectorCountRegister`, `bSectorNumberRegister`,
/// `bCylLowRegister`, `bCylHighRegister` and `bDriveHeadRegister` come first,
/// and byte 10 is inside `dwDriveNumber`, which would send drive number
/// `0x00EC0000` with no command at all. The call fails, the function returns
/// false, and the SSD rule loses a clause it never actually had.
///
/// So the byte is written where the header puts it. Nothing else about the step
/// changes: same ioctl, same 36-byte request, same 548-byte reply, same
/// "rotation rate == 1 means solid state" test at offset 450.
///
/// # Safety
///
/// See [`disk_length`].
///
/// This is the one call in the module that needs a handle opened for read:
/// `SMART_RCV_DRIVE_DATA` reads the drive's own IDENTIFY page. On the handle
/// [`open`] had to settle for, the call is refused, this returns false, and the
/// SSD rule simply loses this clause — `bus` and the seek penalty still decide,
/// which between them cover every drive that answers either.
unsafe fn smart_says_ssd(handle: *mut core::ffi::c_void) -> bool {
    /// Offset of the ATA nominal rotation rate in the IDENTIFY reply:
    /// `sizeof(SENDCMDOUTPARAMS)`'s 16-byte head plus word 217.
    const ROTATION_RATE_OFFSET: usize = 16 + 217 * 2;
    const OUTPUT_SIZE: usize = 548;
    const INPUT_SIZE: usize = 36;
    /// `bCommandRegister` inside `SENDCMDINPARAMS.cBuffer`.
    const COMMAND_OFFSET: usize = 6;
    const ATA_IDENTIFY: u8 = 0xEC;

    let mut input = [0u8; INPUT_SIZE];
    input[COMMAND_OFFSET] = ATA_IDENTIFY;
    let mut output = [0u8; OUTPUT_SIZE];

    if ioctl(handle, SMART_RCV_DRIVE_DATA, &input, &mut output).is_none() {
        return false;
    }

    match output.get(ROTATION_RATE_OFFSET..ROTATION_RATE_OFFSET + 2) {
        Some(bytes) => u16::from_le_bytes([bytes[0], bytes[1]]) == 1,
        None => false,
    }
}

/// One `DeviceIoControl`, with the buffer plumbing done once.
///
/// Returns the bytes the driver wrote, or `None` if the call failed or wrote
/// nothing.
///
/// # Safety
///
/// `handle` must be an open handle to the device the control code belongs to.
/// The code, and the shapes of the two buffers, are the caller's business —
/// this only guarantees that a null pointer is never passed for a zero length.
unsafe fn ioctl(
    handle: *mut core::ffi::c_void,
    code: u32,
    input: &[u8],
    output: &mut [u8],
) -> Option<u32> {
    let mut returned: u32 = 0;

    // SAFETY: both buffers are borrowed for the length passed with them, and
    // each is passed as null only when it is empty, which is what the API
    // expects for a control with no input.
    let ok = unsafe {
        DeviceIoControl(
            handle,
            code,
            if input.is_empty() {
                core::ptr::null_mut()
            } else {
                input.as_ptr() as *mut core::ffi::c_void
            },
            input.len() as u32,
            if output.is_empty() {
                core::ptr::null_mut()
            } else {
                output.as_mut_ptr() as *mut core::ffi::c_void
            },
            output.len() as u32,
            &mut returned,
            core::ptr::null_mut(),
        )
    };

    (ok != 0).then_some(returned)
}

/// Reinterprets a plain-old-data struct as its bytes.
///
/// Sound only for the `#[repr(C)]` fixed-layout structs above, all of which are
/// made of integers — no padding that could hold uninitialised bytes is read
/// back, because they are `Default`-initialised first.
fn as_bytes_mut<T>(value: &mut T) -> &mut [u8] {
    // SAFETY: `value` is a live, exclusively borrowed `T`, and the slice
    // borrows exactly its size.
    unsafe { core::slice::from_raw_parts_mut((value as *mut T).cast::<u8>(), core::mem::size_of::<T>()) }
}

fn u32_at(buffer: &[u8], offset: usize) -> Option<u32> {
    let slice = buffer.get(offset..offset + 4)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

/// A NUL-terminated ANSI string addressed by an offset from the start of the
/// same buffer — the storage descriptor's own convention.
fn ansi_at(buffer: &[u8], offset: u32) -> String {
    if offset == 0 {
        return String::new();
    }

    let start = offset as usize;
    let Some(tail) = buffer.get(start..) else {
        return String::new();
    };

    let end = tail
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(tail.len());

    String::from_utf8_lossy(&tail[..end]).trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_media_rules_are_diskprobes_and_in_its_order() {
        // 1. The bus wins over everything: a USB enclosure with an SSD in it is
        //    `Usb`, because that is what the machine sees and what the user
        //    plugged in.
        assert_eq!(
            MediaType::detect(BusType::Usb, Some(false), true),
            MediaType::Usb
        );
        assert_eq!(
            MediaType::detect(BusType::Usb, None, false),
            MediaType::Usb
        );

        // 2. Any positive signal makes it solid state.
        assert_eq!(
            MediaType::detect(BusType::Nvme, None, false),
            MediaType::Ssd
        );
        assert_eq!(
            MediaType::detect(BusType::Sata, Some(false), false),
            MediaType::Ssd
        );
        assert_eq!(
            MediaType::detect(BusType::Sata, None, true),
            MediaType::Ssd
        );

        // 3. Only an explicit penalty makes it spinning.
        assert_eq!(
            MediaType::detect(BusType::Sata, Some(true), false),
            MediaType::Hdd
        );

        // 4. A device that answered nothing is `Unknown`, and so is one that
        //    explicitly said there is no penalty but is not NVMe — the rule
        //    above catches that as `Ssd`, which is what DiskProbe does.
        assert_eq!(
            MediaType::detect(BusType::Unknown, None, false),
            MediaType::Unknown
        );
        assert_eq!(
            MediaType::detect(BusType::Sas, None, false),
            MediaType::Unknown
        );
    }

    #[test]
    fn a_disk_that_declines_to_answer_is_not_a_spinning_disk() {
        // The whole reason `seek_penalty` is an `Option`: `None` means the
        // driver would not say, which is not the same as "it seeks". Folding
        // the two together would label every NVMe-only machine's SATA disks as
        // mechanical.
        assert_ne!(
            MediaType::detect(BusType::Sata, None, false),
            MediaType::detect(BusType::Sata, Some(true), false)
        );
    }

    #[test]
    fn the_interface_structs_have_the_layout_setupapi_expects() {
        // These are handed to Win32 as blobs, so their sizes are part of the
        // ABI rather than an implementation detail. `SP_DEVICE_INTERFACE_DATA`
        // is 32 bytes on x64 and 28 on x86 — the difference is `ULONG_PTR
        // Reserved` — and a `#[repr(C)]` rewrite that lost the tail would
        // compile and then make `SetupDiEnumDeviceInterfaces` fail with
        // `ERROR_INVALID_PARAMETER`.
        let expected = if cfg!(target_pointer_width = "64") { 32 } else { 28 };
        assert_eq!(core::mem::size_of::<DeviceInterfaceData>(), expected);

        // Unpadded sizes, the same on both architectures because every member
        // is four bytes or a byte.
        assert_eq!(core::mem::size_of::<StorageDeviceNumber>(), 12);
        assert_eq!(core::mem::size_of::<GetLengthInformation>(), 8);

        // `DEVICE_SEEK_PENALTY_DESCRIPTOR` is read back by the driver against
        // its own `sizeof`, which is 12 — the `BOOLEAN` tail is padded.
        assert_eq!(core::mem::size_of::<DeviceSeekPenaltyDescriptor>(), 12);

        // And the GUID is a GUID: four bytes of `Data1` first, so the constant
        // below is the one in the headers rather than a byte-swapped reading of
        // it. `53F56307-B6BF-11D0` in a little-endian word is `07 63 F5 53`.
        let bytes = {
            let guid = GUID_DEVINTERFACE_DISK;
            let mut copy = guid;
            let slice = unsafe {
                core::slice::from_raw_parts(
                    (&mut copy as *mut Guid).cast::<u8>(),
                    core::mem::size_of::<Guid>(),
                )
            };
            slice.to_vec()
        };
        assert_eq!(&bytes[..4], &[0x07, 0x63, 0xF5, 0x53]);
        assert_eq!(&bytes[4..6], &[0xBF, 0xB6]);
        assert_eq!(&bytes[6..8], &[0xD0, 0x11]);
        assert_eq!(&bytes[8..], &[0x94, 0xF2, 0x00, 0xA0, 0xC9, 0x1E, 0xFB, 0x8B]);
    }

    #[test]
    fn a_vendor_and_product_are_composed_the_way_a_volume_composes_them() {
        // Same hardware, named the same way wherever it is named — this is the
        // reason `PhysicalDisk` does not carry its own copy of the rule.
        let disk = PhysicalDisk {
            number: 1,
            bytes: 32 * 1024 * 1024 * 1024,
            vendor: "Kingston".to_string(),
            model: "DTX".to_string(),
            bus: BusType::Usb,
            media: MediaType::Usb,
            removable: true,
            path: String::new(),
        };
        assert_eq!(disk.display_model(), "金士顿 DTX");
    }

    #[test]
    fn a_descriptor_string_is_read_from_the_offset_it_names() {
        // The descriptor addresses its own strings, and a zero offset means the
        // field is absent rather than "at the start" — reading it as the latter
        // would put the whole struct's first bytes into the model name.
        let buffer = b"\x00\x00\x00\x00\x04\x00\x00\x00Kingston\x00DTX\x00";
        assert_eq!(ansi_at(buffer, 0), "");
        assert_eq!(ansi_at(buffer, 8), "Kingston");
        assert_eq!(ansi_at(buffer, 17), "DTX");
        // And an offset past the end is absent, not a panic.
        assert_eq!(ansi_at(buffer, 4096), "");
    }

    #[test]
    fn a_property_query_is_twelve_bytes_whatever_the_id() {
        // The driver reads twelve. A six-byte request would be an overread of
        // whatever happened to follow it on the stack.
        let query = property_query(STORAGE_DEVICE_PROPERTY);
        assert_eq!(query.len(), 12);
        assert_eq!(&query[..4], &[0, 0, 0, 0]);
        // `PropertyStandardQuery` is zero, so both halves of the head are zero
        // for the default property and the *second* id is what proves the
        // layout: it has to land in bytes 0..4 and not in the padding.
        let seek = property_query(STORAGE_DEVICE_SEEK_PENALTY_PROPERTY);
        assert_eq!(&seek[..4], &[7, 0, 0, 0]);
        assert_eq!(&seek[4..8], &[0, 0, 0, 0]);
        assert_eq!(&seek[8..], &[0, 0, 0, 0]);
    }

    #[test]
    fn the_disk_size_is_read_past_the_geometry() {
        // A `DISK_GEOMETRY_EX` as the storage stack really returns it: 24 bytes
        // of geometry whose cylinder count is `0x7201`, then the size.
        let mut buffer = vec![0u8; 56];
        buffer[0..8].copy_from_slice(&0x7201u64.to_le_bytes());
        buffer[12..16].copy_from_slice(&255u32.to_le_bytes());
        buffer[16..20].copy_from_slice(&63u32.to_le_bytes());
        buffer[20..24].copy_from_slice(&512u32.to_le_bytes());
        buffer[24..32].copy_from_slice(&240_055_291_904u64.to_le_bytes());

        assert_eq!(geometry_size(&buffer, 56), Some(240_055_291_904));
        // Reading the cylinder count would be the plausible-looking mistake.
        assert_ne!(geometry_size(&buffer, 56), Some(0x7201));

        // A short reply is not an answer, and neither is a zero size: zero is
        // also what an untouched buffer decodes to, and claiming a drive holds
        // nothing is worse than claiming nothing about it.
        assert_eq!(geometry_size(&buffer, 24), None);
        assert_eq!(geometry_size(&[0u8; 8], 8), None);
        assert_eq!(geometry_size(&buffer[..16], 56), None, "buffer shorter than the reply");
    }
}
