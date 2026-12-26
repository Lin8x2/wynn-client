use serde::{Deserialize, Serialize};
use sysinfo::System;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tier {
    Lite,
    Standard,
    Ultra,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HardwareProfile {
    pub cpu_name: String,
    pub physical_cores: usize,
    pub logical_threads: usize,
    pub total_ram_mb: u64,
    pub gpu_name: String,
    pub gpu_vram_mb: u64,
    pub has_discrete_gpu: bool,
    pub recommended_tier: Tier,
    pub recommended_ram_mb: u64,
    pub reason: String,
}

pub fn detect_hardware() -> HardwareProfile {
    let mut sys = System::new_all();
    sys.refresh_memory();

    let total_ram_mb = sys.total_memory() / (1024 * 1024);
    let logical_threads = sys.cpus().len().max(1);
    let physical_cores = System::physical_core_count().unwrap_or(logical_threads / 2).max(1);
    let cpu_name = sys
        .cpus()
        .first()
        .map(|c| c.brand().trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Unknown CPU".to_string());

    let (gpu_name, gpu_vram_mb, has_discrete_gpu) = detect_best_gpu();
    let (recommended_tier, reason) = decide_tier(total_ram_mb, physical_cores, gpu_vram_mb, has_discrete_gpu);
    let recommended_ram_mb = recommend_ram_mb(total_ram_mb, recommended_tier);

    HardwareProfile {
        cpu_name,
        physical_cores,
        logical_threads,
        total_ram_mb,
        gpu_name,
        gpu_vram_mb,
        has_discrete_gpu,
        recommended_tier,
        recommended_ram_mb,
        reason,
    }
}

fn decide_tier(ram_mb: u64, cores: usize, vram_mb: u64, discrete: bool) -> (Tier, String) {
    if ram_mb < 12_000 || cores < 4 || (!discrete && vram_mb < 2_048) {
        return (
            Tier::Lite,
            format!(
                "記憶體 {} GB、{} 核心、顯存 {} MB，建議先以省電核心模式順跑",
                ram_mb / 1024,
                cores,
                vram_mb
            ),
        );
    }
    if (ram_mb >= 23_000 || (ram_mb >= 15_500 && vram_mb >= 7_800))
        && discrete
        && vram_mb >= 5_800
        && cores >= 6
    {
        return (
            Tier::Ultra,
            format!(
                "偵測到獨立顯卡（顯存約 {} GB）與 {} GB 記憶體，可承受完整光影特效",
                vram_mb / 1024,
                ram_mb / 1024
            ),
        );
    }
    if ram_mb >= 15_500 && cores >= 6 && (vram_mb >= 3_800 || discrete) {
        return (
            Tier::Standard,
            format!(
                "{} GB 記憶體與 {} 核心配置均衡，預設啟用視覺與音效增強模組",
                ram_mb / 1024,
                cores
            ),
        );
    }
    (
        Tier::Lite,
        "為確保戰鬥與讀圖穩定，預設先使用省電模式（可至「模組列表」手動開啟額外特效）".to_string(),
    )
}

fn recommend_ram_mb(total_ram_mb: u64, tier: Tier) -> u64 {
    if total_ram_mb <= 8_500 {
        4_096
    } else if total_ram_mb <= 12_500 {
        5_120
    } else if total_ram_mb <= 17_000 {
        if tier == Tier::Ultra { 7_168 } else { 6_144 }
    } else if total_ram_mb >= 30_000 && tier == Tier::Ultra {
        10_240
    } else {
        8_192
    }
}

#[cfg(target_os = "windows")]
fn detect_best_gpu() -> (String, u64, bool) {
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory1, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE,
    };

    unsafe {
        let Ok(factory): Result<IDXGIFactory1, _> = CreateDXGIFactory1() else {
            return ("Unknown GPU".into(), 0, false);
        };

        let mut best_name = "Integrated Graphics".to_string();
        let mut best_vram_bytes: usize = 0;
        let mut i = 0u32;

        while let Ok(adapter) = factory.EnumAdapters1(i) {
            i += 1;
            let Ok(desc) = adapter.GetDesc1() else { continue };
            if (desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) != 0 {
                continue;
            }
            let vram = desc.DedicatedVideoMemory;
            let name_len = desc
                .Description
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(desc.Description.len());
            let name = String::from_utf16_lossy(&desc.Description[..name_len])
                .trim()
                .to_string();

            if vram > best_vram_bytes {
                best_vram_bytes = vram;
                best_name = name;
            }
        }

        let vram_mb = (best_vram_bytes / (1024 * 1024)) as u64;
        let is_discrete = vram_mb >= 1_900;
        (best_name, vram_mb, is_discrete)
    }
}

#[cfg(not(target_os = "windows"))]
fn detect_best_gpu() -> (String, u64, bool) {
    ("Unknown GPU".into(), 0, false)
}