import re

# ============ model.rs ============
p = 'crates/panda-core/src/model.rs'
s = open(p, encoding='utf-8').read()

start = s.index('pub enum Engine {')
end = s.index('/// `15063` is the build number of Windows 10 version 1703')
new_engine = '''pub enum Engine {
    /// 内置 diskoa：直接改扇区写分区表，XP 起都能用。
    ///
    /// 它是默认。系统自带的 `diskpart` 要到 Windows 10 1703 才肯收缩一个正在
    /// 使用的卷，而这里要分的那块盘在制作时正是被系统挂着的；diskoa 不靠
    /// `diskpart` 的收缩，自己按偏移把分区放在该在的位置。
    Diskoa,
    /// 系统自带 `diskpart`。
    Diskpart,
}

impl Engine {
    /// 顺序就是优先顺序：自动先挑 diskoa，它不在盘上才轮到 diskpart。
    pub const ALL: [Engine; 2] = [Engine::Diskoa, Engine::Diskpart];

    pub fn label(self) -> &'static str {
        match self {
            Engine::Diskoa => "diskoa",
            Engine::Diskpart => "diskpart",
        }
    }

    /// What the choice means, in the row under the dropdown.
    pub fn hint(self) -> &'static str {
        match self {
            Engine::Diskoa => "内置 diskoa，直接改扇区 · 默认，XP 起都能用",
            Engine::Diskpart => "系统自带 diskpart，Win10 1703 及以上可用",
        }
    }

    /// Whether this engine can run on `version` at all.
    ///
    /// `diskpart` only became able to shrink a mounted volume in the 1703
    /// release of Windows 10, and the layout needs that to carve the EFI
    /// volumes out of the data partition. diskoa writes the partition entries
    /// itself and needs none of it. This is the version half of the decision —
    /// whether the program is actually on disk is [`Engine::is_present`].
    pub fn runs_on(self, version: crate::os::WindowsVersion) -> bool {
        match self {
            Engine::Diskoa => true,
            Engine::Diskpart => version.major >= 10 && version.build >= DISKPART_MIN_BUILD,
        }
    }

    /// The engines worth offering on `version`, in preference order.
    pub fn available_on(version: crate::os::WindowsVersion) -> Vec<Engine> {
        Engine::ALL
            .into_iter()
            .filter(|engine| engine.runs_on(version))
            .collect()
    }

    /// Whether the program this engine drives is on disk.
    ///
    /// A host can be new enough for `diskpart` and still not carry it — a
    /// stripped-down PE image, for instance — so the file is checked as well
    /// as the version. `diskpart` is a system tool and is looked up the way
    /// Windows looks it up; a bare `Path::exists` on the name would answer for
    /// the current directory instead.
    pub fn is_present(self, tools: &crate::partition::ToolPaths) -> bool {
        match self {
            Engine::Diskoa => tools.diskoa.is_file(),
            Engine::Diskpart => crate::paths::find_system_tool(&tools.diskpart).is_some(),
        }
    }

    /// Whether this engine can lay out `mode` at all.
    ///
    /// Both can produce all three partitioned shapes. It stays a method rather
    /// than being folded away because the interface asks it while building the
    /// dropdown, and a layout an engine cannot build must not be offered with
    /// it.
    pub fn supports(self, _mode: PartitionMode) -> bool {
        true
    }

    /// The first engine that both suits the host and is on disk.
    pub fn preferred_for(
        version: crate::os::WindowsVersion,
        tools: &crate::partition::ToolPaths,
    ) -> Option<Engine> {
        Engine::available_on(version)
            .into_iter()
            .find(|engine| engine.is_present(tools))
    }
}

'''
s = s[:start] + new_engine + s[end:]

# --- 测试：引擎列表 ---
s = s.replace('''        // Windows 10 from 1703 onwards: all three, `diskpart` first.
        for build in [15_063, 19_041, 22_621] {
            let version = WindowsVersion::new(10, 0, build);
            assert_eq!(
                Engine::available_on(version),
                vec![Engine::Diskpart, Engine::Pecmd, Engine::Gdisk32],
                "build {build}"
            );
        }''','''        // Windows 10 from 1703 onwards: both, diskoa first.
        for build in [15_063, 19_041, 22_621] {
            let version = WindowsVersion::new(10, 0, build);
            assert_eq!(
                Engine::available_on(version),
                vec![Engine::Diskoa, Engine::Diskpart],
                "build {build}"
            );
        }''')

s = s.replace('''            assert_eq!(
                Engine::available_on(version),
                vec![Engine::Pecmd, Engine::Gdisk32],
                "{version:?}"
            );''','''            assert_eq!(
                Engine::available_on(version),
                vec![Engine::Diskoa],
                "{version:?}"
            );''')

s = s.replace('''        // A machine with no engine at all never happens, and `ALL` is what the
        // dropdown is built from, so the two must not drift apart.
        assert_eq!(Engine::ALL.len(), 3);
        assert_eq!(Engine::ALL[0], Engine::Diskpart);''','''        // `ALL` is what the dropdown is built from, so the two must not drift
        // apart — and the first entry is what 自动 picks.
        assert_eq!(Engine::ALL.len(), 2);
        assert_eq!(Engine::ALL[0], Engine::Diskoa);''')

s = s.replace('''        let absent = ToolPaths {
            diskpart: PathBuf::from("no-such-diskpart-7b2e.exe"),
            pecmd: PathBuf::from(r"C:\\no-such-directory\\PECMD.EXE"),
            gdisk32: PathBuf::from(r"C:\\no-such-directory\\gdisk32.exe"),
            bcdedit: PathBuf::from("no-such-bcdedit-7b2e.exe"),
            ..ToolPaths::bundled()
        };''','''        let absent = ToolPaths {
            diskpart: PathBuf::from("no-such-diskpart-7b2e.exe"),
            diskoa: PathBuf::from(r"C:\\no-such-directory\\diskoa.exe"),
            bcdedit: PathBuf::from("no-such-bcdedit-7b2e.exe"),
            ..ToolPaths::bundled()
        };''')

s = s.replace('''        for engine in [Engine::Diskpart, Engine::Pecmd, Engine::Gdisk32] {
            assert!(!engine.is_present(&absent), "{engine:?} claimed to be there");
        }''','''        for engine in [Engine::Diskoa, Engine::Diskpart] {
            assert!(!engine.is_present(&absent), "{engine:?} claimed to be there");
        }''')

open(p, 'w', encoding='utf-8').write(s)
print('model ok')

# ============ paths.rs ============
p = 'crates/panda-core/src/paths.rs'
s = open(p, encoding='utf-8').read()

old = '''/// `Bin\\tools\\PECMD.EXE` — the script host whose `PART`, `DFMT` and `SHOW`
/// commands carry out the layout on systems that have no usable `diskpart`.
///
/// It is also what takes the drive letter off an EFI volume once it has been
/// hidden, which is why it is needed on every layout with an EFI volume rather
/// than only by the engine that partitions with it.
pub fn pecmd_executable() -> PathBuf {
    tools_dir().join("PECMD.EXE")
}

/// `Bin\\tools\\gdisk32.exe` — the oldest of the three partition engines.
///
/// Its disk numbers are one-based, unlike every other tool in the payload.
pub fn gdisk32_executable() -> PathBuf {
    tools_dir().join("gdisk32.exe")
}'''
new = '''/// `Bin\\tools\\diskoa.exe` — the bundled partitioner, and the default engine.
///
/// It writes partition entries straight into the sector, so it can lay out a
/// disk Windows is holding — which is exactly the situation a USB stick is in
/// while it is being made.
pub fn diskoa_executable() -> PathBuf {
    tools_dir().join("diskoa.exe")
}

/// `Bin\\tools\\cdoa.exe` — reads an ISO's directory without mounting it.
///
/// Kept beside diskoa because the pair works as one: `cdoa` lists what is in
/// the image and copies it onto a partition `diskoa` has just made.
pub fn cdoa_executable() -> PathBuf {
    tools_dir().join("cdoa.exe")
}'''
assert old in s, 'paths block'
s = s.replace(old, new)

s = s.replace('''        // The two engines that back up `diskpart` on older systems.
        assert!(pecmd_executable().ends_with(r"Bin\\tools\\PECMD.EXE"));
        assert!(gdisk32_executable().ends_with(r"Bin\\tools\\gdisk32.exe"));''','''        // The bundled partitioner and the ISO reader that feeds it.
        assert!(diskoa_executable().ends_with(r"Bin\\tools\\diskoa.exe"));
        assert!(cdoa_executable().ends_with(r"Bin\\tools\\cdoa.exe"));''')

open(p, 'w', encoding='utf-8').write(s)
print('paths ok')
