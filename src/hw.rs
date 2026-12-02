//! Read-only hardware platform and memory detection aligned with Omarchy v4.6 (`bin/omarchy-hw-platform`
//! and `install/hardware/low-memory.sh`).
//!
//! Uses only sysfs, device-tree, ACPI, DMI, and `/proc/meminfo` (zero external binaries, zero `lspci`
//! calls, zero PCI config-space reads so runtime-suspended hybrid GPUs are never woken).

use std::fmt;
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;
use std::sync::OnceLock;

use serde::Serialize;

/// Omarchy 4.6 low-memory threshold (`install/hardware/low-memory.sh`):
/// `9_437_184 KiB` (`9216 MiB` / `9 GiB`), matched with `<=` to catch 8 GiB hosts
/// while excluding 12 GiB+ machines.
pub const LOW_MEMORY_THRESHOLD_KIB: u64 = 9_437_184;

const PCI_VENDOR_NVIDIA: u16 = 0x10de;
const PCI_DEVICE_N1X: u16 = 0x2e06;
const PCI_DEVICE_GB10: u16 = 0x2e12;

const MAX_PROC_MEMINFO_BYTES: u64 = 64 * 1024;
const MAX_DT_COMPATIBLE_BYTES: u64 = 64 * 1024;
const MAX_DMI_BIOS_BYTES: u64 = 256;
const MAX_PCI_ID_BYTES: u64 = 64;

/// Detected hardware platform with ARM64 SoC / GPU-family fidelity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Platform {
    #[serde(rename = "x86_64")]
    X86_64,
    Aarch64,
    Aarch64Apple,
    Aarch64QualcommX1,
    Aarch64QualcommX2,
    Aarch64Qualcomm,
    Aarch64N1x,
    Aarch64Gb10,
}

impl Platform {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::X86_64 => "x86_64",
            Self::Aarch64 => "aarch64",
            Self::Aarch64Apple => "aarch64-apple",
            Self::Aarch64QualcommX1 => "aarch64-qualcomm-x1",
            Self::Aarch64QualcommX2 => "aarch64-qualcomm-x2",
            Self::Aarch64Qualcomm => "aarch64-qualcomm",
            Self::Aarch64N1x => "aarch64-n1x",
            Self::Aarch64Gb10 => "aarch64-gb10",
        }
    }

    /// Exact 6 upstream `omacom/omarchy@v4.6.0-rc2` `bin/omarchy-hw-platform` IDs.
    pub fn omarchy_id(self) -> &'static str {
        match self {
            Self::X86_64 => "x86",
            Self::Aarch64 => "aarch64",
            Self::Aarch64Apple => "aarch64-apple",
            Self::Aarch64QualcommX1 | Self::Aarch64QualcommX2 | Self::Aarch64Qualcomm => {
                "aarch64-qualcomm"
            }
            Self::Aarch64N1x => "aarch64-n1x",
            Self::Aarch64Gb10 => "aarch64-gb10",
        }
    }

    /// Whether this platform is an ARM64 unified-memory SoC family (Apple Silicon, Qualcomm
    /// Snapdragon X1/X2, NVIDIA N1/N1X, NVIDIA GB10).
    pub fn is_unified_memory_platform(self) -> bool {
        matches!(
            self,
            Self::Aarch64N1x
                | Self::Aarch64Gb10
                | Self::Aarch64QualcommX1
                | Self::Aarch64QualcommX2
                | Self::Aarch64Qualcomm
                | Self::Aarch64Apple
        )
    }
}

impl fmt::Display for Platform {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// System memory snapshot parsed from `/proc/meminfo` (including Omarchy 4.6 `GPUReclaim`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct MemoryInfo {
    pub total_mib: u64,
    pub available_mib: u64,
    pub gpu_reclaim_mib: u64,
    pub low_memory: bool,
    pub unified_memory: bool,
}

/// Full hardware platform & memory snapshot reported by `detect()` / `detect_in()`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct HardwareInfo {
    pub platform: Platform,
    pub omarchy_platform: &'static str,
    pub arch: &'static str,
    pub qualcomm_soc: Option<&'static str>,
    pub n1x_legacy_bios: bool,
    pub memory: MemoryInfo,
}

#[derive(Debug, Clone, Copy)]
struct StaticHardware {
    platform: Platform,
    omarchy_platform: &'static str,
    arch: &'static str,
    qualcomm_soc: Option<&'static str>,
    n1x_legacy_bios: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DtVendor {
    None,
    Apple,
    Qualcomm,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum QualcommGen {
    X1,
    X2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DtInfo {
    vendor: DtVendor,
    qualcomm_gen: Option<QualcommGen>,
    qualcomm_soc: Option<&'static str>,
}

impl DtInfo {
    const fn none() -> Self {
        Self {
            vendor: DtVendor::None,
            qualcomm_gen: None,
            qualcomm_soc: None,
        }
    }
}

fn normalize_arch(arch: &str) -> &'static str {
    match arch {
        "x86_64" => "x86_64",
        "aarch64" => "aarch64",
        "x86" => "x86",
        "i386" => "i386",
        "i686" => "i686",
        "arm" => "arm",
        "armv7l" => "armv7l",
        "riscv64" => "riscv64",
        "powerpc64" => "powerpc64",
        "s390x" => "s390x",
        "loongarch64" => "loongarch64",
        other if other == std::env::consts::ARCH => std::env::consts::ARCH,
        _ => "unknown",
    }
}

fn read_bounded_bytes(path: &Path, limit: u64) -> Option<Vec<u8>> {
    let file = File::open(path).ok()?;
    let mut buf = Vec::new();
    file.take(limit).read_to_end(&mut buf).ok()?;
    Some(buf)
}

fn read_bounded_string(path: &Path, limit: u64) -> Option<String> {
    let bytes = read_bounded_bytes(path, limit)?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

fn classify_qualcomm_soc(lower_token: &str) -> Option<(QualcommGen, &'static str)> {
    match lower_token {
        "qcom,x1e80100" => Some((QualcommGen::X1, "qcom,x1e80100")),
        "qcom,x1e78100" => Some((QualcommGen::X1, "qcom,x1e78100")),
        "qcom,x1p42100" => Some((QualcommGen::X1, "qcom,x1p42100")),
        "qcom,glymur" => Some((QualcommGen::X2, "qcom,glymur")),
        "qcom,mahua" => Some((QualcommGen::X2, "qcom,mahua")),
        "qcom,kalambo" => Some((QualcommGen::X2, "qcom,kalambo")),
        _ => None,
    }
}

fn inspect_dt_file(path: &Path) -> Result<Option<DtInfo>, String> {
    let file = match File::open(path) {
        Ok(f) => f,
        Err(_) => return Ok(None),
    };
    let mut bytes = Vec::new();
    if file.take(MAX_DT_COMPATIBLE_BYTES).read_to_end(&mut bytes).is_err() {
        return Ok(None);
    }

    let mut has_apple = false;
    let mut has_qcom = false;
    let mut qualcomm_gen: Option<QualcommGen> = None;
    let mut qualcomm_soc: Option<&'static str> = None;

    for raw in bytes.split(|&b| b == 0) {
        let token = String::from_utf8_lossy(raw);
        let trimmed = token.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("apple,") {
            has_apple = true;
        } else if lower.starts_with("qcom,") {
            has_qcom = true;
            if let Some((qgen, soc)) = classify_qualcomm_soc(&lower) {
                if let Some(prev_gen) = qualcomm_gen
                    && prev_gen != qgen
                {
                    return Err(
                        "contradictory platform identity: device-tree compatible reports conflicting Qualcomm SoC generations"
                            .to_string(),
                    );
                }
                if qualcomm_gen.is_none() {
                    qualcomm_gen = Some(qgen);
                    qualcomm_soc = Some(soc);
                }
            }
        }
    }

    if has_apple && has_qcom {
        return Err(
            "contradictory platform identity: device-tree compatible contains both apple and qcom tokens"
                .to_string(),
        );
    }

    let vendor = if has_apple {
        DtVendor::Apple
    } else if has_qcom {
        DtVendor::Qualcomm
    } else {
        DtVendor::None
    };

    Ok(Some(DtInfo {
        vendor,
        qualcomm_gen,
        qualcomm_soc,
    }))
}

fn inspect_device_tree(sys_root: &Path, proc_root: &Path) -> Result<DtInfo, String> {
    let proc_dt = inspect_dt_file(&proc_root.join("device-tree/compatible"))?;
    let sys_dt = inspect_dt_file(&sys_root.join("firmware/devicetree/base/compatible"))?;

    match (proc_dt, sys_dt) {
        (None, None) => Ok(DtInfo::none()),
        (Some(info), None) | (None, Some(info)) => Ok(info),
        (Some(p), Some(s)) => {
            if p.vendor != s.vendor {
                return Err(
                    "contradictory platform identity: /proc/device-tree/compatible and /sys/firmware/devicetree/base/compatible disagree"
                        .to_string(),
                );
            }
            if let (Some(pg), Some(sg)) = (p.qualcomm_gen, s.qualcomm_gen)
                && pg != sg
            {
                return Err(
                    "contradictory platform identity: device-tree compatible files report conflicting Qualcomm SoC generations"
                        .to_string(),
                );
            }
            Ok(DtInfo {
                vendor: p.vendor,
                qualcomm_gen: p.qualcomm_gen.or(s.qualcomm_gen),
                qualcomm_soc: p.qualcomm_soc.or(s.qualcomm_soc),
            })
        }
    }
}

fn has_acpi_n1x(sys_root: &Path) -> bool {
    let Ok(entries) = fs::read_dir(sys_root.join("bus/acpi/devices")) else {
        return false;
    };
    for entry in entries.flatten() {
        if entry
            .file_name()
            .to_str()
            .is_some_and(|name| name.starts_with("NVDA0200:"))
            && entry.path().is_dir()
        {
            return true;
        }
    }
    false
}

fn read_pci_id(path: &Path) -> Option<u16> {
    let raw = read_bounded_string(path, MAX_PCI_ID_BYTES)?;
    let trimmed = raw.trim();
    let hex = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
        .unwrap_or(trimmed);
    if hex.is_empty() || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u16::from_str_radix(hex, 16).ok()
}

fn scan_pci_nvidia_arm(sys_root: &Path) -> (bool, bool) {
    let Ok(entries) = fs::read_dir(sys_root.join("bus/pci/devices")) else {
        return (false, false);
    };
    let mut has_n1x_pci = false;
    let mut has_gb10 = false;
    for entry in entries.flatten() {
        let dev_path = entry.path();
        if !dev_path.is_dir() {
            continue;
        }
        let Some(vendor) = read_pci_id(&dev_path.join("vendor")) else {
            continue;
        };
        if vendor != PCI_VENDOR_NVIDIA {
            continue;
        }
        let Some(device) = read_pci_id(&dev_path.join("device")) else {
            continue;
        };
        if device == PCI_DEVICE_N1X {
            has_n1x_pci = true;
        } else if device == PCI_DEVICE_GB10 {
            has_gb10 = true;
        }
    }
    (has_n1x_pci, has_gb10)
}

fn is_legacy_dmi_bios(sys_root: &Path) -> bool {
    read_bounded_string(&sys_root.join("class/dmi/id/bios_version"), MAX_DMI_BIOS_BYTES)
        .is_some_and(|s| s.starts_with("0."))
}

/// Parses `/proc/meminfo` under `proc_root` for `MemTotal`, `MemAvailable`, and `GPUReclaim`.
pub fn memory_info_in(proc_root: &Path, platform: Platform) -> MemoryInfo {
    let mut mem_total_kib = 0u64;
    let mut mem_available_kib = 0u64;
    let mut gpu_reclaim_kib = 0u64;

    if let Some(content) = read_bounded_string(&proc_root.join("meminfo"), MAX_PROC_MEMINFO_BYTES) {
        for line in content.lines() {
            let Some((key, rest)) = line.split_once(':') else {
                continue;
            };
            let Some(val) = rest
                .split_whitespace()
                .next()
                .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
                .and_then(|s| s.parse::<u64>().ok())
            else {
                continue;
            };
            match key.trim() {
                "MemTotal" => mem_total_kib = val,
                "MemAvailable" => mem_available_kib = val,
                "GPUReclaim" => gpu_reclaim_kib = val,
                _ => {}
            }
        }
    }

    MemoryInfo {
        total_mib: mem_total_kib / 1024,
        available_mib: mem_available_kib.saturating_add(gpu_reclaim_kib) / 1024,
        gpu_reclaim_mib: gpu_reclaim_kib / 1024,
        low_memory: mem_total_kib > 0 && mem_total_kib <= LOW_MEMORY_THRESHOLD_KIB,
        unified_memory: platform.is_unified_memory_platform(),
    }
}

/// Detects hardware platform and memory properties under synthetic or real `sys_root`/`proc_root`.
///
/// Fails closed (`Err`) on any of the 5 Omarchy platform contradiction classes:
/// 1. Same DT `compatible` file contains both `apple,*` and `qcom,*` (or conflicting X1/X2 tokens).
/// 2. `/proc/device-tree/compatible` and `/sys/firmware/devicetree/base/compatible` disagree.
/// 3. Both NVIDIA N1X and GB10 markers are present simultaneously.
/// 4. NVIDIA N1X or GB10 is detected alongside an `apple` or `qcom` device tree.
/// 5. Any ARM-specific marker (`apple`, `qcom`, `n1x`, `gb10`) is detected when `arch != "aarch64"`.
pub fn detect_in(sys_root: &Path, proc_root: &Path, arch: &str) -> Result<HardwareInfo, String> {
    let dt = inspect_device_tree(sys_root, proc_root)?;
    let has_n1x_acpi = has_acpi_n1x(sys_root);
    let (has_n1x_pci, has_gb10) = scan_pci_nvidia_arm(sys_root);
    let has_n1x = has_n1x_acpi || has_n1x_pci;

    if has_n1x && has_gb10 {
        return Err(
            "contradictory platform identity: both NVIDIA N1X and GB10 markers detected"
                .to_string(),
        );
    }
    if (has_n1x || has_gb10) && dt.vendor != DtVendor::None {
        return Err(
            "contradictory platform identity: NVIDIA ARM platform detected alongside apple/qcom device-tree"
                .to_string(),
        );
    }
    if arch != "aarch64" && (dt.vendor != DtVendor::None || has_n1x || has_gb10) {
        return Err(format!(
            "contradictory platform identity: ARM64 platform markers detected on non-aarch64 arch '{arch}'"
        ));
    }

    let (platform, qualcomm_soc) = if arch != "aarch64" {
        (Platform::X86_64, None)
    } else if has_n1x {
        (Platform::Aarch64N1x, None)
    } else if has_gb10 {
        (Platform::Aarch64Gb10, None)
    } else {
        match dt.vendor {
            DtVendor::Apple => (Platform::Aarch64Apple, None),
            DtVendor::Qualcomm => {
                if sys_root.join("firmware/efi").is_dir() {
                    let plat = match dt.qualcomm_gen {
                        Some(QualcommGen::X1) => Platform::Aarch64QualcommX1,
                        Some(QualcommGen::X2) => Platform::Aarch64QualcommX2,
                        None => Platform::Aarch64Qualcomm,
                    };
                    (plat, dt.qualcomm_soc)
                } else {
                    (Platform::Aarch64, None)
                }
            }
            DtVendor::None => (Platform::Aarch64, None),
        }
    };

    let n1x_legacy_bios = platform == Platform::Aarch64N1x && is_legacy_dmi_bios(sys_root);
    let memory = memory_info_in(proc_root, platform);

    Ok(HardwareInfo {
        platform,
        omarchy_platform: platform.omarchy_id(),
        arch: normalize_arch(arch),
        qualcomm_soc,
        n1x_legacy_bios,
        memory,
    })
}

fn static_hardware() -> StaticHardware {
    static CACHE: OnceLock<StaticHardware> = OnceLock::new();
    *CACHE.get_or_init(|| {
        match detect_in(Path::new("/sys"), Path::new("/proc"), std::env::consts::ARCH) {
            Ok(info) => StaticHardware {
                platform: info.platform,
                omarchy_platform: info.omarchy_platform,
                arch: info.arch,
                qualcomm_soc: info.qualcomm_soc,
                n1x_legacy_bios: info.n1x_legacy_bios,
            },
            Err(_) => {
                let fallback = if std::env::consts::ARCH == "aarch64" {
                    Platform::Aarch64
                } else {
                    Platform::X86_64
                };
                StaticHardware {
                    platform: fallback,
                    omarchy_platform: fallback.omarchy_id(),
                    arch: std::env::consts::ARCH,
                    qualcomm_soc: None,
                    n1x_legacy_bios: false,
                }
            }
        }
    })
}

/// Cached static hardware platform for the running host.
pub fn platform() -> Platform {
    static_hardware().platform
}

/// Live `/proc/meminfo` snapshot (never cached; reflects dynamic `MemAvailable` and `GPUReclaim`).
pub fn memory_info() -> MemoryInfo {
    memory_info_in(Path::new("/proc"), platform())
}

/// Cached low-memory flag based on boot-fixed `MemTotal <= 9_437_184 KiB` (zero I/O on hot loops).
pub fn is_low_memory() -> bool {
    static LOW_MEM: OnceLock<bool> = OnceLock::new();
    *LOW_MEM.get_or_init(|| memory_info().low_memory)
}

/// Full hardware snapshot: cached static platform identity + live `/proc/meminfo`.
pub fn detect() -> HardwareInfo {
    let s = static_hardware();
    HardwareInfo {
        platform: s.platform,
        omarchy_platform: s.omarchy_platform,
        arch: s.arch,
        qualcomm_soc: s.qualcomm_soc,
        n1x_legacy_bios: s.n1x_legacy_bios,
        memory: memory_info_in(Path::new("/proc"), s.platform),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_SEQ: AtomicU64 = AtomicU64::new(1);

    struct FakeRoot {
        root: PathBuf,
        sys: PathBuf,
        proc: PathBuf,
    }

    impl FakeRoot {
        fn new(label: &str) -> Self {
            let root = std::env::temp_dir().join(format!(
                "omastudio_hw_{label}_{}_{}",
                std::process::id(),
                TEST_SEQ.fetch_add(1, Ordering::Relaxed)
            ));
            let sys = root.join("sys");
            let proc = root.join("proc");
            fs::create_dir_all(&sys).unwrap();
            fs::create_dir_all(&proc).unwrap();
            Self { root, sys, proc }
        }

        fn write_sys(&self, rel: &str, bytes: &[u8]) {
            let path = self.sys.join(rel);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).unwrap();
            }
            fs::write(path, bytes).unwrap();
        }

        fn mkdir_sys(&self, rel: &str) {
            fs::create_dir_all(self.sys.join(rel)).unwrap();
        }

        fn write_proc(&self, rel: &str, bytes: &[u8]) {
            let path = self.proc.join(rel);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).unwrap();
            }
            fs::write(path, bytes).unwrap();
        }

        fn add_pci(&self, slot: &str, vendor: &str, device: &str) {
            self.write_sys(&format!("bus/pci/devices/{slot}/vendor"), vendor.as_bytes());
            self.write_sys(&format!("bus/pci/devices/{slot}/device"), device.as_bytes());
        }
    }

    impl Drop for FakeRoot {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn platform_serde_as_str_omarchy_id_and_unified_memory() {
        let cases = [
            (Platform::X86_64, "x86_64", "x86", false),
            (Platform::Aarch64, "aarch64", "aarch64", false),
            (Platform::Aarch64Apple, "aarch64-apple", "aarch64-apple", true),
            (Platform::Aarch64QualcommX1, "aarch64-qualcomm-x1", "aarch64-qualcomm", true),
            (Platform::Aarch64QualcommX2, "aarch64-qualcomm-x2", "aarch64-qualcomm", true),
            (Platform::Aarch64Qualcomm, "aarch64-qualcomm", "aarch64-qualcomm", true),
            (Platform::Aarch64N1x, "aarch64-n1x", "aarch64-n1x", true),
            (Platform::Aarch64Gb10, "aarch64-gb10", "aarch64-gb10", true),
        ];
        for (plat, expected_str, expected_omarchy, expected_unified) in cases {
            assert_eq!(plat.as_str(), expected_str);
            assert_eq!(plat.to_string(), expected_str);
            assert_eq!(serde_json::to_string(&plat).unwrap(), format!("\"{expected_str}\""));
            assert_eq!(plat.omarchy_id(), expected_omarchy);
            assert_eq!(plat.is_unified_memory_platform(), expected_unified);
        }
    }

    #[test]
    fn detect_x86_64_clean_and_non_aarch64() {
        let f = FakeRoot::new("x86");
        f.write_sys("class/dmi/id/bios_version", b"0.0.1\n");
        for arch in ["x86_64", "i686", "riscv64"] {
            let info = detect_in(&f.sys, &f.proc, arch).unwrap();
            assert_eq!(info.platform, Platform::X86_64);
            assert_eq!(info.omarchy_platform, "x86");
            assert_eq!(info.arch, arch);
            assert_eq!(info.qualcomm_soc, None);
            assert!(!info.n1x_legacy_bios);
            assert!(!info.memory.unified_memory);
        }
    }

    #[test]
    fn detect_generic_aarch64_and_raspberry_pi() {
        let f = FakeRoot::new("rpi");
        let empty = detect_in(&f.sys, &f.proc, "aarch64").unwrap();
        assert_eq!(empty.platform, Platform::Aarch64);
        assert_eq!(empty.omarchy_platform, "aarch64");
        assert!(!empty.memory.unified_memory);

        f.write_sys(
            "firmware/devicetree/base/compatible",
            b"raspberrypi,5-model-b\0brcm,bcm2712\0",
        );
        // Discrete NVIDIA RTX 4090 (0x2684) on generic ARM64 server must NOT match N1X or GB10.
        f.add_pci("0000:01:00.0", "0x10de\n", "0x2684\n");
        let rpi = detect_in(&f.sys, &f.proc, "aarch64").unwrap();
        assert_eq!(rpi.platform, Platform::Aarch64);
        assert_eq!(rpi.omarchy_platform, "aarch64");
        assert_eq!(rpi.qualcomm_soc, None);
        assert!(!rpi.n1x_legacy_bios);
    }

    #[test]
    fn detect_apple_silicon_dt_case_and_strict_prefix() {
        let f1 = FakeRoot::new("apple_lower");
        f1.write_proc("device-tree/compatible", b"apple,j314\0apple,t6000\0");
        let info = detect_in(&f1.sys, &f1.proc, "aarch64").unwrap();
        assert_eq!(info.platform, Platform::Aarch64Apple);
        assert_eq!(info.omarchy_platform, "aarch64-apple");
        assert!(info.memory.unified_memory);

        let f2 = FakeRoot::new("apple_upper");
        f2.write_sys("firmware/devicetree/base/compatible", b"APPLE,T8103\0");
        let info2 = detect_in(&f2.sys, &f2.proc, "aarch64").unwrap();
        assert_eq!(info2.platform, Platform::Aarch64Apple);

        let f3 = FakeRoot::new("apple_false_pos");
        f3.write_sys(
            "firmware/devicetree/base/compatible",
            b"pineapple,board\0myapple,x\0apple\0",
        );
        let info3 = detect_in(&f3.sys, &f3.proc, "aarch64").unwrap();
        assert_eq!(info3.platform, Platform::Aarch64);
    }

    #[test]
    fn detect_qualcomm_x1_x2_other_and_uefi_gate() {
        // X1 Hamoa + ThinkPad T14s dual-token + X1 Purwa + prefixed board token
        let x1_cases: &[(&[u8], &str)] = &[
            (b"lenovo,yoga-slim7x\0qcom,x1e80100\0", "qcom,x1e80100"),
            (
                b"lenovo,thinkpad-t14s-gen6\0qcom,x1e78100\0qcom,x1e80100\0",
                "qcom,x1e78100",
            ),
            (b"asus,vivobook-s15\0qcom,x1p42100\0", "qcom,x1p42100"),
            (b"qcom,x1e80100-crd\0qcom,x1e80100\0", "qcom,x1e80100"),
        ];
        for (idx, (dt, expected_soc)) in x1_cases.iter().enumerate() {
            let f = FakeRoot::new(&format!("qcom_x1_{idx}"));
            f.write_sys("firmware/devicetree/base/compatible", dt);
            f.mkdir_sys("firmware/efi");
            let info = detect_in(&f.sys, &f.proc, "aarch64").unwrap();
            assert_eq!(info.platform, Platform::Aarch64QualcommX1);
            assert_eq!(info.omarchy_platform, "aarch64-qualcomm");
            assert_eq!(info.qualcomm_soc, Some(*expected_soc));
            assert!(info.memory.unified_memory);
        }

        // X2 Glymur / Mahua / Kalambo + uppercase ASCII case folding
        let x2_cases: &[(&[u8], &str)] = &[
            (b"qcom,glymur\0", "qcom,glymur"),
            (b"qcom,mahua\0", "qcom,mahua"),
            (b"qcom,kalambo\0", "qcom,kalambo"),
            (b"QCOM,GLYMUR\0", "qcom,glymur"),
        ];
        for (idx, (dt, expected_soc)) in x2_cases.iter().enumerate() {
            let f = FakeRoot::new(&format!("qcom_x2_{idx}"));
            f.write_proc("device-tree/compatible", dt);
            f.mkdir_sys("firmware/efi");
            let info = detect_in(&f.sys, &f.proc, "aarch64").unwrap();
            assert_eq!(info.platform, Platform::Aarch64QualcommX2);
            assert_eq!(info.omarchy_platform, "aarch64-qualcomm");
            assert_eq!(info.qualcomm_soc, Some(*expected_soc));
            assert!(info.memory.unified_memory);
        }

        // Other Qualcomm SoC with UEFI
        let f_other = FakeRoot::new("qcom_other");
        f_other.write_sys("firmware/devicetree/base/compatible", b"qcom,sc8280xp\0");
        f_other.mkdir_sys("firmware/efi");
        let other = detect_in(&f_other.sys, &f_other.proc, "aarch64").unwrap();
        assert_eq!(other.platform, Platform::Aarch64Qualcomm);
        assert_eq!(other.omarchy_platform, "aarch64-qualcomm");
        assert_eq!(other.qualcomm_soc, None);

        // Non-UEFI Qualcomm (missing efi dir, and efi as regular file) -> generic Aarch64
        let f_no_efi = FakeRoot::new("qcom_no_efi");
        f_no_efi.write_sys("firmware/devicetree/base/compatible", b"qcom,x1e80100\0");
        let no_efi = detect_in(&f_no_efi.sys, &f_no_efi.proc, "aarch64").unwrap();
        assert_eq!(no_efi.platform, Platform::Aarch64);
        assert_eq!(no_efi.qualcomm_soc, None);
        assert!(!no_efi.memory.unified_memory);

        f_no_efi.write_sys("firmware/efi", b"not-a-dir");
        let efi_file = detect_in(&f_no_efi.sys, &f_no_efi.proc, "aarch64").unwrap();
        assert_eq!(efi_file.platform, Platform::Aarch64);
        assert_eq!(efi_file.qualcomm_soc, None);

        // Substring non-match guard
        let f_sub = FakeRoot::new("qcom_sub");
        f_sub.write_sys("firmware/devicetree/base/compatible", b"vendor,qcom,y\0qcom\0");
        f_sub.mkdir_sys("firmware/efi");
        let sub = detect_in(&f_sub.sys, &f_sub.proc, "aarch64").unwrap();
        assert_eq!(sub.platform, Platform::Aarch64);

        // Both DT files agreeing, one generic qcom + one specific X2 -> merges cleanly
        let f_merge = FakeRoot::new("qcom_merge");
        f_merge.write_proc("device-tree/compatible", b"qcom,board\0");
        f_merge.write_sys("firmware/devicetree/base/compatible", b"qcom,glymur\0");
        f_merge.mkdir_sys("firmware/efi");
        let merged = detect_in(&f_merge.sys, &f_merge.proc, "aarch64").unwrap();
        assert_eq!(merged.platform, Platform::Aarch64QualcommX2);
        assert_eq!(merged.qualcomm_soc, Some("qcom,glymur"));
    }

    #[test]
    fn detect_n1x_acpi_pci_symlink_and_bios_versions() {
        // ACPI directory + legacy BIOS 0.60.1
        let f_acpi = FakeRoot::new("n1x_acpi");
        f_acpi.mkdir_sys("bus/acpi/devices/NVDA0200:00");
        f_acpi.write_sys("class/dmi/id/bios_version", b"0.60.1\n");
        let info = detect_in(&f_acpi.sys, &f_acpi.proc, "aarch64").unwrap();
        assert_eq!(info.platform, Platform::Aarch64N1x);
        assert_eq!(info.omarchy_platform, "aarch64-n1x");
        assert!(info.n1x_legacy_bios);
        assert!(info.memory.unified_memory);

        // Legacy BIOS with CRLF must also match `^0\.`
        f_acpi.write_sys("class/dmi/id/bios_version", b"0.60.1\r\n");
        let crlf = detect_in(&f_acpi.sys, &f_acpi.proc, "aarch64").unwrap();
        assert!(crlf.n1x_legacy_bios);

        // Release BIOS versions and leading-whitespace strings must NOT trip n1x_legacy_bios
        // (matches upstream Omarchy `[[ $bios_version =~ ^0\. ]]` verbatim).
        for bios in ["1.0.4\n", "H7407BA.302\n", "10.0.1\n", " 0.60.1\n", "\t0.60.1\n", "\n0.60.1\n"] {
            f_acpi.write_sys("class/dmi/id/bios_version", bios.as_bytes());
            let rel = detect_in(&f_acpi.sys, &f_acpi.proc, "aarch64").unwrap();
            assert_eq!(rel.platform, Platform::Aarch64N1x);
            assert!(!rel.n1x_legacy_bios, "bios {bios:?} should not be legacy");
        }
        let _ = fs::remove_file(f_acpi.sys.join("class/dmi/id/bios_version"));
        assert!(!detect_in(&f_acpi.sys, &f_acpi.proc, "aarch64").unwrap().n1x_legacy_bios);

        // Real Linux sysfs uses symlinks in /sys/bus/{acpi,pci}/devices/*
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let f_sym = FakeRoot::new("n1x_symlink");
            let real_acpi = f_sym.sys.join("devices/LNXSYSTM:00/NVDA0200:00");
            fs::create_dir_all(&real_acpi).unwrap();
            fs::create_dir_all(f_sym.sys.join("bus/acpi/devices")).unwrap();
            symlink(&real_acpi, f_sym.sys.join("bus/acpi/devices/NVDA0200:00")).unwrap();
            let sym_info = detect_in(&f_sym.sys, &f_sym.proc, "aarch64").unwrap();
            assert_eq!(sym_info.platform, Platform::Aarch64N1x);

            let f_pci_sym = FakeRoot::new("n1x_pci_symlink");
            let real_pci = f_pci_sym.sys.join("devices/pci0000:00/0000:01:00.0");
            fs::create_dir_all(&real_pci).unwrap();
            fs::write(real_pci.join("vendor"), b"0X10DE\n").unwrap();
            fs::write(real_pci.join("device"), b"0x2E06\n").unwrap();
            fs::create_dir_all(f_pci_sym.sys.join("bus/pci/devices")).unwrap();
            symlink(&real_pci, f_pci_sym.sys.join("bus/pci/devices/0000:01:00.0")).unwrap();
            let pci_sym = detect_in(&f_pci_sym.sys, &f_pci_sym.proc, "aarch64").unwrap();
            assert_eq!(pci_sym.platform, Platform::Aarch64N1x);
        }

        // Regular file at NVDA0200:00 must NOT match ACPI N1X
        let f_file = FakeRoot::new("n1x_file_not_dir");
        f_file.write_sys("bus/acpi/devices/NVDA0200:00", b"");
        assert_eq!(
            detect_in(&f_file.sys, &f_file.proc, "aarch64").unwrap().platform,
            Platform::Aarch64
        );

        // Mismatched PCI vendor (0x1002:0x2e06) must NOT match N1X
        let f_wrong_vendor = FakeRoot::new("n1x_wrong_vendor");
        f_wrong_vendor.add_pci("0000:01:00.0", "0x1002\n", "0x2e06\n");
        assert_eq!(
            detect_in(&f_wrong_vendor.sys, &f_wrong_vendor.proc, "aarch64").unwrap().platform,
            Platform::Aarch64
        );

        // Malformed signed PCI hex ("0x+10de" / "0x+2e06") must be rejected -> generic Aarch64
        let f_signed_pci = FakeRoot::new("n1x_signed_pci");
        f_signed_pci.add_pci("0000:01:00.0", "0x+10de\n", "0x+2e06\n");
        assert_eq!(
            detect_in(&f_signed_pci.sys, &f_signed_pci.proc, "aarch64").unwrap().platform,
            Platform::Aarch64
        );

        // Combined ACPI + PCI N1X is valid (no contradiction)
        let f_both = FakeRoot::new("n1x_both");
        f_both.mkdir_sys("bus/acpi/devices/NVDA0200:00");
        f_both.add_pci("0000:01:00.0", "0x10de\n", "0x2e06\n");
        assert_eq!(
            detect_in(&f_both.sys, &f_both.proc, "aarch64").unwrap().platform,
            Platform::Aarch64N1x
        );
    }

    #[test]
    fn detect_gb10_pci() {
        let f = FakeRoot::new("gb10");
        f.add_pci("0000:01:00.0", "0x10de\n", "0x2E12\n");
        let info = detect_in(&f.sys, &f.proc, "aarch64").unwrap();
        assert_eq!(info.platform, Platform::Aarch64Gb10);
        assert_eq!(info.omarchy_platform, "aarch64-gb10");
        assert!(info.memory.unified_memory);
        assert!(!info.n1x_legacy_bios);
    }

    #[test]
    fn fail_closed_contradictions_all_five_classes() {
        // Rule 1a: same DT file has both apple,* and qcom,*
        let r1 = FakeRoot::new("r1_apple_qcom");
        r1.write_sys("firmware/devicetree/base/compatible", b"apple,j314\0qcom,x1e80100\0");
        assert!(detect_in(&r1.sys, &r1.proc, "aarch64").is_err());

        // Rule 1b: same DT file has both X1 and X2
        let r1b = FakeRoot::new("r1_x1_x2");
        r1b.write_sys("firmware/devicetree/base/compatible", b"qcom,x1e80100\0qcom,glymur\0");
        assert!(detect_in(&r1b.sys, &r1b.proc, "aarch64").is_err());

        // Rule 2a: proc DT (apple) vs sys DT (qcom)
        let r2a = FakeRoot::new("r2_apple_vs_qcom");
        r2a.write_proc("device-tree/compatible", b"apple,j314\0");
        r2a.write_sys("firmware/devicetree/base/compatible", b"qcom,x1e80100\0");
        assert!(detect_in(&r2a.sys, &r2a.proc, "aarch64").is_err());

        // Rule 2b: proc DT (apple) vs sys DT (empty/generic)
        let r2b = FakeRoot::new("r2_apple_vs_empty");
        r2b.write_proc("device-tree/compatible", b"apple,j314\0");
        r2b.write_sys("firmware/devicetree/base/compatible", b"");
        assert!(detect_in(&r2b.sys, &r2b.proc, "aarch64").is_err());

        // Rule 2c: proc X1 vs sys X2
        let r2c = FakeRoot::new("r2_x1_vs_x2");
        r2c.write_proc("device-tree/compatible", b"qcom,x1e80100\0");
        r2c.write_sys("firmware/devicetree/base/compatible", b"qcom,glymur\0");
        r2c.mkdir_sys("firmware/efi");
        assert!(detect_in(&r2c.sys, &r2c.proc, "aarch64").is_err());

        // Rule 3: both N1X (ACPI or PCI) and GB10 simultaneously
        let r3a = FakeRoot::new("r3_acpi_gb10");
        r3a.mkdir_sys("bus/acpi/devices/NVDA0200:00");
        r3a.add_pci("0000:02:00.0", "0x10de\n", "0x2e12\n");
        assert!(detect_in(&r3a.sys, &r3a.proc, "aarch64").is_err());

        let r3b = FakeRoot::new("r3_pci_gb10");
        r3b.add_pci("0000:01:00.0", "0x10de\n", "0x2e06\n");
        r3b.add_pci("0000:02:00.0", "0x10de\n", "0x2e12\n");
        assert!(detect_in(&r3b.sys, &r3b.proc, "aarch64").is_err());

        // Rule 4: N1X or GB10 alongside apple or qcom DT (even without EFI!)
        for (name, is_gb10, dt) in [
            ("n1x_apple", false, b"apple,j314\0".as_slice()),
            ("n1x_qcom", false, b"qcom,x1e80100\0".as_slice()),
            ("gb10_apple", true, b"apple,j314\0".as_slice()),
            ("gb10_qcom", true, b"qcom,glymur\0".as_slice()),
        ] {
            let r4 = FakeRoot::new(&format!("r4_{name}"));
            if is_gb10 {
                r4.add_pci("0000:01:00.0", "0x10de\n", "0x2e12\n");
            } else {
                r4.mkdir_sys("bus/acpi/devices/NVDA0200:00");
            }
            r4.write_sys("firmware/devicetree/base/compatible", dt);
            assert!(detect_in(&r4.sys, &r4.proc, "aarch64").is_err(), "rule 4 failed for {name}");
        }

        // Rule 5: non-aarch64 with any ARM marker (apple, qcom without EFI, N1X ACPI, N1X PCI, GB10)
        let r5_apple = FakeRoot::new("r5_apple");
        r5_apple.write_proc("device-tree/compatible", b"apple,j314\0");
        assert!(detect_in(&r5_apple.sys, &r5_apple.proc, "x86_64").is_err());

        let r5_qcom = FakeRoot::new("r5_qcom");
        r5_qcom.write_sys("firmware/devicetree/base/compatible", b"qcom,x1e80100\0");
        assert!(detect_in(&r5_qcom.sys, &r5_qcom.proc, "x86_64").is_err());

        let r5_n1x_acpi = FakeRoot::new("r5_n1x_acpi");
        r5_n1x_acpi.mkdir_sys("bus/acpi/devices/NVDA0200:00");
        assert!(detect_in(&r5_n1x_acpi.sys, &r5_n1x_acpi.proc, "x86_64").is_err());

        let r5_n1x_pci = FakeRoot::new("r5_n1x_pci");
        r5_n1x_pci.add_pci("0000:01:00.0", "0x10de\n", "0x2e06\n");
        assert!(detect_in(&r5_n1x_pci.sys, &r5_n1x_pci.proc, "x86_64").is_err());

        let r5_gb10 = FakeRoot::new("r5_gb10");
        r5_gb10.add_pci("0000:01:00.0", "0x10de\n", "0x2e12\n");
        assert!(detect_in(&r5_gb10.sys, &r5_gb10.proc, "x86_64").is_err());
    }

    #[test]
    fn memory_info_parsing_gpu_reclaim_boundary_overflow_and_missing() {
        // Missing /proc/meminfo must NOT trip low_memory
        let f_missing = FakeRoot::new("mem_missing");
        let missing = memory_info_in(&f_missing.proc, Platform::X86_64);
        assert_eq!(
            missing,
            MemoryInfo {
                total_mib: 0,
                available_mib: 0,
                gpu_reclaim_mib: 0,
                low_memory: false,
                unified_memory: false,
            }
        );

        // Exact boundary <= 9_437_184 KiB (9216 MiB)
        let f_bound = FakeRoot::new("mem_bound");
        f_bound.write_proc("meminfo", b"MemTotal:        9437184 kB\nMemAvailable:    4194304 kB\n");
        let at_limit = memory_info_in(&f_bound.proc, Platform::Aarch64QualcommX1);
        assert_eq!(at_limit.total_mib, 9216);
        assert_eq!(at_limit.available_mib, 4096);
        assert!(at_limit.low_memory);
        assert!(at_limit.unified_memory);

        f_bound.write_proc("meminfo", b"MemTotal:        9437185 kB\nMemAvailable:    4194304 kB\n");
        let above_limit = memory_info_in(&f_bound.proc, Platform::Aarch64QualcommX1);
        assert!(!above_limit.low_memory);

        // GPUReclaim added in KiB before / 1024
        f_bound.write_proc(
            "meminfo",
            b"MemTotal:        7800000 kB\nMemAvailable:    2048000 kB\nGPUReclaim:      1048576 kB\n",
        );
        let reclaim = memory_info_in(&f_bound.proc, Platform::Aarch64N1x);
        assert_eq!(reclaim.gpu_reclaim_mib, 1024);
        assert_eq!(reclaim.available_mib, 3024);
        assert!(reclaim.low_memory);
        assert!(reclaim.unified_memory);

        // KiB addition rounding: 512 + 512 KiB = 1 MiB
        f_bound.write_proc(
            "meminfo",
            b"MemTotal:       16777216 kB\nMemAvailable:        512 kB\nGPUReclaim:          512 kB\n",
        );
        let rounded = memory_info_in(&f_bound.proc, Platform::Aarch64Apple);
        assert_eq!(rounded.available_mib, 1);
        assert_eq!(rounded.gpu_reclaim_mib, 0);
        assert!(!rounded.low_memory);

        // Overflow saturation safety
        f_bound.write_proc(
            "meminfo",
            b"MemTotal:       16777216 kB\nMemAvailable: 18446744073709551615 kB\nGPUReclaim: 2048 kB\n",
        );
        let sat = memory_info_in(&f_bound.proc, Platform::Aarch64Gb10);
        assert_eq!(sat.available_mib, u64::MAX / 1024);

        // Signed "+1024 kB" values must be rejected (strict unsigned ASCII digits only)
        f_bound.write_proc(
            "meminfo",
            b"MemTotal:        +1024 kB\nMemAvailable:    +1024 kB\nGPUReclaim:      +1024 kB\n",
        );
        let signed = memory_info_in(&f_bound.proc, Platform::Aarch64N1x);
        assert_eq!(signed.total_mib, 0);
        assert_eq!(signed.available_mib, 0);
        assert_eq!(signed.gpu_reclaim_mib, 0);
        assert!(!signed.low_memory);
    }

    #[test]
    fn live_detect_and_memory_info_never_panic() {
        let info = detect();
        assert_eq!(info.arch, std::env::consts::ARCH);
        assert_eq!(info.platform, platform());
        assert_eq!(info.omarchy_platform, info.platform.omarchy_id());
        let mem = memory_info();
        assert_eq!(mem.unified_memory, info.platform.is_unified_memory_platform());
        assert_eq!(is_low_memory(), mem.low_memory);
    }
}
