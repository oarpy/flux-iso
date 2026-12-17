//! CPU, memory and GPU facts from `/proc` text and command output.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CpuLevel {
    X86_64,
    V3,
    V4,
}

fn flags_line(cpuinfo: &str) -> Option<&str> {
    cpuinfo.lines().find(|l| l.starts_with("flags")).and_then(|l| l.split_once(':')).map(|(_, v)| v)
}

/// `ld.so --help` lists the supported hwcaps levels; v4 additionally needs avx512f (some CPUs report v4 without it).
pub fn cpu_level(ldso_help: &str, cpuinfo: &str) -> CpuLevel {
    let avx512 = flags_line(cpuinfo).is_some_and(|f| format!(" {} ", f.trim()).contains(" avx512f "));
    if ldso_help.contains("x86-64-v4 (supported") && avx512 {
        CpuLevel::V4
    } else if ldso_help.contains("x86-64-v3 (supported") || ldso_help.contains("x86-64-v4 (supported") {
        CpuLevel::V3
    } else {
        CpuLevel::X86_64
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CpuVendor {
    Intel,
    Amd,
    Other,
}

/// The `vendor_id` of the first processor in `/proc/cpuinfo`.
pub fn cpu_vendor(cpuinfo: &str) -> CpuVendor {
    let id =
        cpuinfo.lines().find(|l| l.starts_with("vendor_id")).and_then(|l| l.split_once(':')).map(|(_, v)| v.trim());
    match id {
        Some("GenuineIntel") => CpuVendor::Intel,
        Some("AuthenticAMD") => CpuVendor::Amd,
        _ => CpuVendor::Other,
    }
}

pub fn cpu_model(cpuinfo: &str) -> Option<String> {
    let line = cpuinfo.lines().find(|l| l.starts_with("model name"))?;
    let name = line.split_once(':')?.1.trim();
    (!name.is_empty()).then(|| name.to_string())
}

pub fn mem_total_bytes(meminfo: &str) -> Option<u64> {
    let line = meminfo.lines().find(|l| l.starts_with("MemTotal:"))?;
    let kb: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kb * 1024)
}

/// Splits a `lspci -mm` line into its fields (quoted strings are one field; quotes dropped).
fn fields(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    for c in line.chars() {
        match c {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

pub fn gpu_names(lspci_mm: &str) -> Vec<String> {
    const CLASSES: [&str; 3] = ["VGA compatible controller", "3D controller", "Display controller"];
    lspci_mm
        .lines()
        .filter_map(|l| {
            let f = fields(l);
            (f.len() >= 4 && CLASSES.contains(&f[1].as_str())).then(|| format!("{} {}", f[2], f[3]))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const V4: &str = include_str!("../../tests/fixtures/ldso-v4.txt");
    const V3: &str = include_str!("../../tests/fixtures/ldso-v3.txt");
    const AVX512: &str = "model name\t: X\nflags\t\t: fpu avx avx2 avx512f avx512bw\n";
    const PLAIN: &str = "model name\t: AMD Ryzen 7 5800X 8-Core Processor\nflags\t\t: fpu avx avx2\n";

    #[test]
    fn v4_needs_help_and_avx512f() {
        assert_eq!(cpu_level(V4, AVX512), CpuLevel::V4);
    }

    #[test]
    fn v4_without_avx512f_is_v3() {
        assert_eq!(cpu_level(V4, PLAIN), CpuLevel::V3);
    }

    #[test]
    fn v3_text_is_v3() {
        assert_eq!(cpu_level(V3, AVX512), CpuLevel::V3);
    }

    #[test]
    fn neither_is_baseline() {
        assert_eq!(cpu_level("x86-64-v2 (supported, searched)\n", PLAIN), CpuLevel::X86_64);
        assert_eq!(cpu_level("", ""), CpuLevel::X86_64);
    }

    #[test]
    fn vendor_from_cpuinfo() {
        assert_eq!(cpu_vendor("processor\t: 0\nvendor_id\t: GenuineIntel\n"), CpuVendor::Intel);
        assert_eq!(cpu_vendor("vendor_id\t: AuthenticAMD\n"), CpuVendor::Amd);
        assert_eq!(cpu_vendor(""), CpuVendor::Other);
    }

    #[test]
    fn model_and_memory() {
        assert_eq!(cpu_model(PLAIN).as_deref(), Some("AMD Ryzen 7 5800X 8-Core Processor"));
        assert_eq!(cpu_model("flags: x"), None);
        assert_eq!(mem_total_bytes("MemTotal:       32768000 kB\nMemFree: 1 kB\n"), Some(32768000 * 1024));
        assert_eq!(mem_total_bytes("nothing"), None);
    }

    #[test]
    fn gpus_amd_vga_and_nvidia_3d() {
        let gpus = gpu_names(include_str!("../../tests/fixtures/lspci-mm.txt"));
        assert_eq!(
            gpus,
            [
                "Advanced Micro Devices, Inc. [AMD/ATI] Navi 21 [Radeon RX 6800/6800 XT / 6900 XT]",
                "NVIDIA Corporation GA107M [GeForce RTX 3050 Mobile]"
            ]
        );
    }
}
