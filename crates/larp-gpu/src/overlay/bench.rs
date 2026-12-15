//! Vice City built-in in-game Benchmark Mode (`F6` hotkey).
//!
//! Zero overhead when idle (a single relaxed atomic load per presented frame).
//! Press `F6` during gameplay to run a 30-second real-time benchmark with a live
//! Vice-City HUD progress bar, full percentile scorecard (Avg, Median, 1% Low,
//! 0.1% Low, Min/Max, P95/P99 ms, Avg Draws, Peak VRAM/RAM, Grade S/A/B/C/D),
//! and automatic report export to `logs\benchmark-<timestamp>.txt`.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU8, AtomicU32, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use super::{Band, Panel, Row, Span, Tone};

const IDLE: u8 = 0;
const RUNNING: u8 = 1;
const RESULT: u8 = 2;

const BENCH_DURATION: Duration = Duration::from_secs(30);
const RESULT_HOLD: Duration = Duration::from_secs(25);
const REFRESH: Duration = Duration::from_millis(250);
const COLUMNS: u16 = 60;

static PHASE: AtomicU8 = AtomicU8::new(IDLE);
static LAST_DRAWS: AtomicU32 = AtomicU32::new(0);

struct BenchState {
    started: Instant,
    refreshed: Instant,
    finished_at: Option<Instant>,
    times_ms: Vec<f32>,
    draw_samples: Vec<u32>,
    peak_vram_mb: u64,
    peak_ram_mb: u64,
    saved_path: Option<String>,
}

static STATE: Mutex<Option<BenchState>> = Mutex::new(None);

/// Records the latest per-second average draw calls/frame from `host.rs`.
pub(crate) fn on_draws(draws: u32) {
    LAST_DRAWS.store(draws, Ordering::Relaxed);
}

/// Whether the 30-second in-game benchmark is currently recording.
pub fn is_active() -> bool {
    PHASE.load(Ordering::Acquire) == RUNNING
}

/// Toggles the Vice City Benchmark Mode (`F6`):
/// - Idle -> start 30 s capture
/// - Running -> finish early & display scorecard
/// - Showing Result -> hide scorecard & return to Idle
pub fn toggle() {
    let cur = PHASE.load(Ordering::Acquire);
    match cur {
        IDLE => {
            let now = Instant::now();
            let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
            *guard = Some(BenchState {
                started: now,
                refreshed: now - REFRESH,
                finished_at: None,
                times_ms: Vec::with_capacity(3000),
                draw_samples: Vec::with_capacity(64),
                peak_vram_mb: 0,
                peak_ram_mb: 0,
                saved_path: None,
            });
            drop(guard);
            PHASE.store(RUNNING, Ordering::Release);
            tracing::info!("benchmark: 30s in-game benchmark started (F6)");
            super::show_at_top(running_panel(0.0, &[], 0));
        }
        RUNNING => {
            finish_now();
        }
        _ => {
            PHASE.store(IDLE, Ordering::Release);
            *STATE.lock().unwrap_or_else(|e| e.into_inner()) = None;
            super::hide_top();
        }
    }
}

/// Called once per presented game frame from `host.rs`.
#[inline(always)]
pub(crate) fn on_frame(now: Instant, dt_ms: f32) {
    let phase = PHASE.load(Ordering::Relaxed);
    if phase == IDLE {
        return;
    }
    if phase == RESULT {
        let expired = STATE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .and_then(|s| s.finished_at)
            .is_some_and(|at| now.duration_since(at) >= RESULT_HOLD);
        if expired {
            PHASE.store(IDLE, Ordering::Release);
            *STATE.lock().unwrap_or_else(|e| e.into_inner()) = None;
            super::hide_top();
        }
        return;
    }
    let mut should_finish = false;
    let mut panel_to_show = None;
    {
        let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
        let Some(s) = guard.as_mut() else {
            PHASE.store(IDLE, Ordering::Release);
            return;
        };
        if dt_ms.is_finite() && dt_ms > 0.1 && dt_ms < 5000.0 {
            s.times_ms.push(dt_ms);
        }
        let elapsed = now.duration_since(s.started);
        if elapsed >= BENCH_DURATION {
            should_finish = true;
        } else if now.duration_since(s.refreshed) >= REFRESH {
            s.refreshed = now;
            let dr = LAST_DRAWS.load(Ordering::Relaxed);
            if dr > 0 {
                s.draw_samples.push(dr);
            }
            sample_memory(s);
            panel_to_show = Some(running_panel(elapsed.as_secs_f32(), &s.times_ms, dr));
        }
    }
    if should_finish {
        finish_now();
    } else if let Some(panel) = panel_to_show {
        super::show_at_top(panel);
    }
}

fn sample_memory(s: &mut BenchState) {
    let vram_mb = crate::hostmem::now().total(crate::hostmem::Place::Card) >> 20;
    s.peak_vram_mb = s.peak_vram_mb.max(vram_mb);
    #[cfg(windows)]
    {
        let ram_mb = process_private_mb();
        s.peak_ram_mb = s.peak_ram_mb.max(ram_mb);
    }
}

#[cfg(windows)]
fn process_private_mb() -> u64 {
    #[repr(C)]
    #[derive(Default)]
    struct ProcessMemoryCountersEx {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
        private_usage: usize,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut std::ffi::c_void;
        fn K32GetProcessMemoryInfo(
            process: *mut std::ffi::c_void,
            counters: *mut ProcessMemoryCountersEx,
            cb: u32,
        ) -> i32;
    }
    let mut info = ProcessMemoryCountersEx {
        cb: std::mem::size_of::<ProcessMemoryCountersEx>() as u32,
        ..Default::default()
    };
    // SAFETY: valid ProcessMemoryCountersEx struct for the current process handle.
    let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &raw mut info, info.cb) };
    if ok != 0 { (info.private_usage as u64) >> 20 } else { 0 }
}

/// Summary statistics computed from captured frame times.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Summary {
    pub(crate) frames: usize,
    pub(crate) duration_s: f32,
    pub(crate) avg_fps: f32,
    pub(crate) med_fps: f32,
    pub(crate) low_1pct_fps: f32,
    pub(crate) low_01pct_fps: f32,
    pub(crate) min_fps: f32,
    pub(crate) max_fps: f32,
    pub(crate) p95_ms: f32,
    pub(crate) p99_ms: f32,
    pub(crate) avg_draws: u32,
    pub(crate) peak_vram_mb: u64,
    pub(crate) peak_ram_mb: u64,
    pub(crate) grade: &'static str,
}

pub(crate) fn summarize(
    times_ms: &[f32],
    duration_s: f32,
    draw_samples: &[u32],
    peak_vram_mb: u64,
    peak_ram_mb: u64,
) -> Summary {
    if times_ms.is_empty() {
        return Summary {
            frames: 0,
            duration_s,
            avg_fps: 0.0,
            med_fps: 0.0,
            low_1pct_fps: 0.0,
            low_01pct_fps: 0.0,
            min_fps: 0.0,
            max_fps: 0.0,
            p95_ms: 0.0,
            p99_ms: 0.0,
            avg_draws: 0,
            peak_vram_mb,
            peak_ram_mb,
            grade: "-",
        };
    }
    let mut sorted = times_ms.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let n = sorted.len();
    let total_ms: f32 = sorted.iter().sum();
    let avg_ms = total_ms / n as f32;
    let avg_fps = 1000.0 / avg_ms.max(0.01);
    let med_ms = sorted[n / 2];
    let med_fps = 1000.0 / med_ms.max(0.01);
    let p95_ms = sorted[(((n - 1) as f32) * 0.95).ceil() as usize];
    let p99_ms = sorted[(((n - 1) as f32) * 0.99).ceil() as usize];
    let p999_ms = sorted[(((n - 1) as f32) * 0.999).ceil() as usize];
    let low_1pct_fps = 1000.0 / p99_ms.max(0.01);
    let low_01pct_fps = 1000.0 / p999_ms.max(0.01);
    let max_fps = 1000.0 / sorted[0].max(0.01);
    let min_fps = 1000.0 / sorted[n - 1].max(0.01);
    let avg_draws = if draw_samples.is_empty() {
        0
    } else {
        (draw_samples.iter().map(|&d| u64::from(d)).sum::<u64>() / draw_samples.len() as u64) as u32
    };
    let grade = if avg_fps >= 60.0 && low_1pct_fps >= 45.0 {
        "S"
    } else if avg_fps >= 45.0 && low_1pct_fps >= 30.0 {
        "A"
    } else if avg_fps >= 35.0 {
        "B"
    } else if avg_fps >= 25.0 {
        "C"
    } else {
        "D"
    };
    Summary {
        frames: n,
        duration_s,
        avg_fps,
        med_fps,
        low_1pct_fps,
        low_01pct_fps,
        min_fps,
        max_fps,
        p95_ms,
        p99_ms,
        avg_draws,
        peak_vram_mb,
        peak_ram_mb,
        grade,
    }
}

fn finish_now() {
    let summary_and_path = {
        let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
        let Some(s) = guard.as_mut() else {
            PHASE.store(IDLE, Ordering::Release);
            return;
        };
        sample_memory(s);
        let dur = s.started.elapsed().as_secs_f32().max(0.1);
        let sum = summarize(&s.times_ms, dur, &s.draw_samples, s.peak_vram_mb, s.peak_ram_mb);
        let saved = write_report(&sum);
        s.saved_path = saved.clone();
        s.finished_at = Some(Instant::now());
        (sum, saved)
    };
    PHASE.store(RESULT, Ordering::Release);
    let (sum, saved) = summary_and_path;
    tracing::info!(
        frames = sum.frames,
        duration_s = format_args!("{:.1}", sum.duration_s),
        avg_fps = format_args!("{:.2}", sum.avg_fps),
        med_fps = format_args!("{:.2}", sum.med_fps),
        low_1pct = format_args!("{:.2}", sum.low_1pct_fps),
        low_01pct = format_args!("{:.2}", sum.low_01pct_fps),
        p99_ms = format_args!("{:.1}", sum.p99_ms),
        grade = sum.grade,
        saved = saved.as_deref().unwrap_or("none"),
        "benchmark: in-game benchmark finished"
    );
    super::show_at_top(result_panel(&sum, saved.as_deref()));
}

fn write_report(s: &Summary) -> Option<String> {
    let base = std::env::var_os("LARP_DATA_DIR")
        .map(std::path::PathBuf::from)
        .and_then(|p| p.parent().map(|d| d.join("logs")))
        .or_else(|| std::env::current_dir().ok().map(|d| d.join("logs")))?;
    let _ = std::fs::create_dir_all(&base);
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    let path = base.join(format!("benchmark-{secs}.txt"));
    let body = format!(
        "VICECORE - IN-GAME BENCHMARK REPORT\r\n\
         Grade:         {}\r\n\
         Duration:      {:.1} s ({} frames)\r\n\
         Average FPS:   {:.2} fps\r\n\
         Median FPS:    {:.2} fps\r\n\
         1% Low FPS:    {:.2} fps (P99 {:.1} ms)\r\n\
         0.1% Low FPS:  {:.2} fps\r\n\
         Min / Max FPS: {:.1} / {:.1} fps\r\n\
         P95 Frametime: {:.1} ms\r\n\
         Avg Draws:     {} draws/frame\r\n\
         Peak RAM/VRAM: {} MB RAM / {} MB VRAM\r\n",
        s.grade,
        s.duration_s,
        s.frames,
        s.avg_fps,
        s.med_fps,
        s.low_1pct_fps,
        s.p99_ms,
        s.low_01pct_fps,
        s.min_fps,
        s.max_fps,
        s.p95_ms,
        s.avg_draws,
        s.peak_ram_mb,
        s.peak_vram_mb,
    );
    std::fs::write(&path, body).ok()?;
    Some(path.file_name()?.to_string_lossy().into_owned())
}

fn span(column: u16, text: impl Into<String>, tone: Tone) -> Span {
    Span { column, text: text.into(), tone }
}

fn running_panel(elapsed_s: f32, times_ms: &[f32], draws: u32) -> Panel {
    let total_s = BENCH_DURATION.as_secs_f32();
    let frac = (elapsed_s / total_s).clamp(0.0, 1.0);
    let filled = (frac * f32::from(u16::MAX)) as u16;
    let first_half = filled / 2;
    let second_half = filled.saturating_sub(first_half);
    let timer = format!("{elapsed_s:.1}s / {total_s:.0}s");
    let timer_col = COLUMNS.saturating_sub(timer.len() as u16 + 1);
    let stats = if times_ms.len() >= 10 {
        let sum = summarize(times_ms, elapsed_s.max(0.1), &[], 0, 0);
        format!(
            "AVG {:4.1} FPS  1% {:4.1}  P99 {:4.1}ms  DRAWS {}",
            sum.avg_fps, sum.low_1pct_fps, sum.p99_ms, draws
        )
    } else {
        "Sampling frames... move camera or drive naturally".to_owned()
    };
    Panel {
        columns: COLUMNS,
        rows: vec![
            Row {
                band: Band::Title,
                spans: vec![
                    span(1, "VICECORE · BENCHMARK (F6 STOP)", Tone::Heading),
                    span(timer_col, timer, Tone::Value),
                ],
            },
            Row {
                band: Band::Meter {
                    parts: vec![(first_half, [6, 182, 212]), (second_half, [236, 72, 153])],
                    mark: None,
                    thick: 6,
                },
                spans: Vec::new(),
            },
            Row { band: Band::Plain, spans: vec![span(1, stats, Tone::Now)] },
        ],
    }
}

fn result_panel(s: &Summary, saved: Option<&str>) -> Panel {
    let grade_tone = match s.grade {
        "S" | "A" => Tone::Now,
        "B" => Tone::Value,
        _ => Tone::Fixed,
    };
    let grade_badge = format!("[GRADE {}]", s.grade);
    let grade_col = COLUMNS.saturating_sub(grade_badge.len() as u16 + 1);
    let footer = match saved {
        Some(name) => format!("Saved logs\\{name}  ·  Press F6 to close"),
        None => "Press F6 to close or run benchmark again".to_owned(),
    };
    Panel {
        columns: COLUMNS,
        rows: vec![
            Row {
                band: Band::Title,
                spans: vec![
                    span(1, "VICECORE · BENCHMARK SCORECARD", Tone::Heading),
                    span(grade_col, grade_badge, grade_tone),
                ],
            },
            Row {
                band: Band::Plain,
                spans: vec![
                    span(1, format!("AVG {:5.1} FPS", s.avg_fps), Tone::Value),
                    span(18, format!("MED {:5.1} FPS", s.med_fps), Tone::Text),
                    span(36, format!("1% LOW {:5.1} FPS", s.low_1pct_fps), grade_tone),
                ],
            },
            Row {
                band: Band::Plain,
                spans: vec![
                    span(1, format!("0.1% {:4.1} FPS", s.low_01pct_fps), Tone::Text),
                    span(18, format!("MIN/MAX {:.0}/{:.0}", s.min_fps, s.max_fps), Tone::Text),
                    span(36, format!("P95/P99 {:.1}/{:.1}ms", s.p95_ms, s.p99_ms), Tone::Dim),
                ],
            },
            Row {
                band: Band::Plain,
                spans: vec![
                    span(1, format!("FRAMES {} ({:.1}s)", s.frames, s.duration_s), Tone::Dim),
                    span(24, format!("DRAWS {}", s.avg_draws), Tone::Dim),
                    span(38, format!("VRAM {}M RAM {}M", s.peak_vram_mb, s.peak_ram_mb), Tone::Dim),
                ],
            },
            Row { band: Band::Rule, spans: Vec::new() },
            Row { band: Band::Plain, spans: vec![span(1, footer, Tone::Later)] },
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summarize_computes_percentiles_and_grades_accurately() {
        let mut samples = vec![16.0f32; 990]; // 62.5 FPS
        samples.extend([20.0f32; 9]); // P99 = 20 ms -> 50 FPS
        samples.push(25.0); // min = 40 FPS
        let sum = summarize(&samples, 16.045, &[4200, 4400], 7100, 3400);
        assert_eq!(sum.frames, 1000);
        assert!(sum.avg_fps > 60.0);
        assert!((sum.low_1pct_fps - 50.0).abs() < 0.2);
        assert_eq!(sum.grade, "S");
        assert_eq!(sum.avg_draws, 4300);
        assert_eq!(sum.peak_vram_mb, 7100);
        assert_eq!(sum.peak_ram_mb, 3400);
    }
}
