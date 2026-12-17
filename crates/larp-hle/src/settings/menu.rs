//! Unified 1-button In-Game Hub (`F10`, with `F12` jumping straight to Mods).
//!
//! Consolidates every live-editable Display setting, curated high-impact
//! Graphics/RT control, the live Mods Manager (`.dll`/`.asi`/`.luau`), and all
//! `F`-key utilities (`F3` Perf HUD, `F6` Benchmark, `F7` First-Person, `F8`
//! Vehicle Auto-Center, `F9` Frame Reset, `F11` Mouse Lock, Mouse Sensitivity)
//! into a single clean 4-tab overlay. Uneditable restart-only knobs, env-locked
//! variables, dead console variables, and wrong-GPU vendor options are hidden
//! automatically so every row shown is important and editable live.

use std::time::{Duration, Instant};

use larp_game::settings::{Target, When};
use larp_gpu::overlay::{self, Band, Panel, Row, Span, Tone};

use super::{Pick, QUEUED, State, file, save, state};

/// The menu's actions, as bits of what is held.
pub const UP: u32 = 1;
pub const DOWN: u32 = 2;
pub const LEFT: u32 = 4;
pub const RIGHT: u32 = 8;
pub const CONFIRM: u32 = 0x10;
pub const BACK: u32 = 0x20;
pub const PREV_PAGE: u32 = 0x40;
pub const NEXT_PAGE: u32 = 0x80;
pub const TOGGLE: u32 = 0x100;
/// Not the menu's: F7 switches the `first_person` option, menu open or not.
pub const FIRST_PERSON: u32 = 0x200;
/// F12 opens or closes the Unified Hub directly on the Mods tab.
pub const TOGGLE_MODS: u32 = 0x400;
/// F5 opens or closes the dedicated DLSS 5 Neural Rendering live settings panel (AMD & NVIDIA).
pub const TOGGLE_DLSS5: u32 = 0x800;

const DIRECTIONS: u32 = UP | DOWN | LEFT | RIGHT;
/// A direction held repeats after this, then this often.
const REPEAT_AFTER: Duration = Duration::from_millis(350);
const REPEAT_EVERY: Duration = Duration::from_millis(90);

const COLUMNS: u16 = 80;
/// Options shown at once; the list scrolls past them.
const VISIBLE: usize = 14;
const LABEL_AT: u16 = 2;
const VALUE_AT: u16 = 40;
const BADGE_AT: u16 = 66;
/// Rows of the selected item's description.
const ABOUT_ROWS: usize = 2;
/// Rows of live status / effect guidance.
const EFFECT_ROWS: usize = 1;

const DISPLAY_PAGE: usize = 0;
const GRAPHICS_PAGE: usize = 1;
const DLSS5_PAGE: usize = 2;
const MODS_PAGE: usize = 3;
const TOOLS_PAGE: usize = 4;
const PAGE_COUNT: usize = 5;
const TOOLS_COUNT: usize = 7;

const VENDOR_AMD: u32 = 0x1002;
const VENDOR_NVIDIA: u32 = 0x10DE;
const VENDOR_INTEL: u32 = 0x8086;

/// Curated live-editable Display & FPS options (in priority order).
const DISPLAY_KEYS: &[&str] = &[
    "frame_rate",
    "upscaler",
    "upscaler_mode",
    "frame_generation",
    "frame_generator",
    "upscaler_sharpening",
    "antilag2",
    "reflex",
    "neural_rendering",
    "neural_rendering_scale",
    "exposure",
    "gamma",
    "borderless",
    "language",
];

/// Curated high-impact live-editable Graphics & Ray Tracing options.
const GRAPHICS_KEYS: &[&str] = &[
    "vrs_enabled",
    "texture_detail",
    "motion_blur",
    "taa",
    "rt_directional_shadows",
    "rt_local_shadows",
    "rt_dynamic_shadows",
    "directional_shadow_quality",
    "shadow_soft_shadows",
    "reflection_quality",
    "global_illumination_quality",
    "volumetrics_quality",
    "water_quality",
    "lod_scale",
];

#[derive(Default)]
pub(super) struct Menu {
    open: bool,
    page: usize,
    /// Per tab: the row the cursor is on and the first row shown.
    cursor: [usize; PAGE_COUNT],
    top: [usize; PAGE_COUNT],
    /// While a setting value is being chosen: its index in the option's picks
    /// (0 = default).
    edit: Option<usize>,
    /// Live mods discovered in `mods\` and `mods\disabled\` for `MODS_PAGE`.
    mods: Vec<crate::mods_runtime::ModEntry>,
    /// What was held at the last poll.
    held: u32,
    /// The direction repeating and when it repeats next.
    repeat: Option<(u32, Instant)>,
    /// Closed, and the title gets nothing until all is let go.
    swallow: bool,
    /// Feedback line shown at the bottom of the panel after an action.
    note: Option<String>,
}

/// Dedicated DLSS 5 Neural Rendering live-editable controls (opened directly via F5 on AMD & NVIDIA).
const DLSS5_KEYS: &[&str] = &[
    "neural_rendering",
    "neural_rendering_scale",
    "neural_rendering_style",
    "neural_rendering_intensity",
    "neural_rendering_structure",
    "neural_rendering_tone",
    "neural_rendering_skin",
];

/// Returns whether a setting key belongs on this host GPU vendor.
/// DLSS 5 Neural Rendering works cross-vendor (NVIDIA NGX/openNR + AMD/Intel Compute NR).
fn vendor_supports_key(key: &str, vendor: Option<u32>) -> bool {
    match (key, vendor) {
        ("reflex", Some(VENDOR_AMD | VENDOR_INTEL)) => false,
        ("antilag2", Some(VENDOR_NVIDIA | VENDOR_INTEL)) => false,
        _ => true,
    }
}

/// Whether `opt` should be shown in the clean Unified Hub:
/// - must be editable live (`When::Now` or `When::Reset`), never `When::Start`
/// - must not be locked read-only by an environment variable (`opt.env.is_none()`)
/// - must match the active GPU vendor (`vendor_supports_key`)
fn is_hub_editable(opt: &super::Opt, live: bool, vendor: Option<u32>) -> bool {
    if opt.env.is_some() {
        return false;
    }
    if !vendor_supports_key(opt.def.key, vendor) {
        return false;
    }
    matches!(opt.when(live), When::Now | When::Reset)
}

/// Curated, live-editable option indices for `DISPLAY_PAGE`, `GRAPHICS_PAGE`, or `DLSS5_PAGE`.
fn on_page(s: &State, page: usize) -> Vec<usize> {
    let keys = match page {
        DISPLAY_PAGE => DISPLAY_KEYS,
        GRAPHICS_PAGE => GRAPHICS_KEYS,
        DLSS5_PAGE => DLSS5_KEYS,
        _ => return Vec::new(),
    };
    let vendor = larp_gpu::adapter_vendor();
    let mut out = Vec::with_capacity(keys.len());
    for &key in keys {
        if let Some(idx) = s.opts.iter().position(|o| o.def.key == key)
            && is_hub_editable(&s.opts[idx], s.live, vendor)
        {
            out.push(idx);
        }
    }
    out
}

fn refresh_mods(s: &mut State) {
    s.menu.mods = crate::mods_runtime::scan_mods();
    let total = s.menu.mods.len() + 1;
    if s.menu.cursor[MODS_PAGE] >= total {
        s.menu.cursor[MODS_PAGE] = total.saturating_sub(1);
    }
    if s.menu.top[MODS_PAGE] > s.menu.cursor[MODS_PAGE] {
        s.menu.top[MODS_PAGE] = s.menu.cursor[MODS_PAGE];
    }
}

/// Where `pick` stands in an option's picks: the default first.
fn index(pick: Pick) -> usize {
    pick.map_or(0, |i| i + 1)
}

fn pick(index: usize) -> Pick {
    index.checked_sub(1)
}

/// Whether the menu is shown (mouse and keyboard lets the mouse go while it is).
pub fn is_open() -> bool {
    state().as_ref().is_some_and(|s| s.menu.open)
}

/// The menu's share of a poll of the input: `held`, the actions held now,
/// and whether anything at all is pressed. True if the title is to get no
/// input from this poll.
pub fn input(held: u32, anything: bool) -> bool {
    let mut guard = state();
    let Some(s) = guard.as_mut() else {
        return false;
    };
    let pressed = held & !s.menu.held;
    s.menu.held = held;
    if pressed & FIRST_PERSON != 0
        && let Some(o) = s.opts.iter().position(|o| o.def.target == Target::FirstPerson)
    {
        change(s, o, Some(usize::from(!crate::firstperson::on())));
        if s.menu.open {
            show(s);
        }
    }
    if pressed & TOGGLE_DLSS5 != 0 {
        if s.menu.open && s.menu.page == DLSS5_PAGE {
            close(s);
        } else {
            s.menu.open = true;
            s.menu.edit = None;
            s.menu.note = None;
            s.menu.swallow = false;
            s.menu.page = DLSS5_PAGE;
            show(s);
        }
        return true;
    }
    if pressed & TOGGLE_MODS != 0 {
        if s.menu.open && s.menu.page == MODS_PAGE {
            close(s);
        } else {
            s.menu.open = true;
            s.menu.edit = None;
            s.menu.note = None;
            s.menu.swallow = false;
            s.menu.page = MODS_PAGE;
            refresh_mods(s);
            show(s);
        }
        return true;
    }
    if pressed & TOGGLE != 0 {
        if s.menu.open {
            close(s);
        } else {
            s.menu.open = true;
            s.menu.edit = None;
            s.menu.note = None;
            s.menu.swallow = false;
            if s.menu.page == MODS_PAGE {
                refresh_mods(s);
            }
            show(s);
        }
        return true;
    }
    if !s.menu.open {
        if s.menu.swallow && anything {
            return true;
        }
        s.menu.swallow = false;
        return false;
    }
    let now = Instant::now();
    let mut act = pressed;
    match s.menu.repeat {
        _ if pressed & DIRECTIONS != 0 => {
            let d = pressed & DIRECTIONS;
            s.menu.repeat = Some((d & d.wrapping_neg(), now + REPEAT_AFTER));
        }
        Some((d, _)) if held & d == 0 => s.menu.repeat = None,
        Some((d, at)) if now >= at => {
            act |= d;
            s.menu.repeat = Some((d, now + REPEAT_EVERY));
        }
        _ => {}
    }
    if act != 0 {
        act_on(s, act);
        if s.menu.open {
            show(s);
        }
    }
    true
}

/// Triggers the title's frame reset (toggles "taa" and restores it 2 s later) to
/// clear post-load shadow/light flicker on 12 GB+ GPUs.
pub fn reset_frame(why: &'static str) {
    static RUNNING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    static REST: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(usize::MAX);
    if RUNNING.swap(true, std::sync::atomic::Ordering::AcqRel) {
        return;
    }
    let _ = std::thread::Builder::new().name("larp frame reset".into()).spawn(move || {
        for step in 0..2 {
            {
                let mut g = state();
                let Some(s) = g.as_mut() else { break };
                let Some(o) = s.opts.iter().position(|o| o.def.key == "taa") else { break };
                let n = s.opts[o].def.choices.len();
                if step == 0 {
                    let now = s.opts[o].wanted;
                    REST.store(now.map_or(usize::MAX, |i| i), std::sync::atomic::Ordering::Relaxed);
                    tracing::info!(why, "settings: frame reset asked (taa toggled and put back)");
                    change(s, o, Some(now.map_or(0, |i| (i + 1) % n)));
                } else {
                    let back = REST.load(std::sync::atomic::Ordering::Relaxed);
                    change(s, o, if back == usize::MAX { None } else { Some(back) });
                }
            }
            std::thread::sleep(Duration::from_secs(2));
        }
        RUNNING.store(false, std::sync::atomic::Ordering::Release);
    });
}

fn close(s: &mut State) {
    s.menu.open = false;
    s.menu.edit = None;
    s.menu.repeat = None;
    s.menu.note = None;
    s.menu.swallow = true;
    overlay::hide();
}

fn switch_page(s: &mut State, delta: isize) {
    let next = (s.menu.page as isize + delta).rem_euclid(PAGE_COUNT as isize) as usize;
    s.menu.page = next;
    s.menu.edit = None;
    s.menu.note = None;
    if next == MODS_PAGE {
        refresh_mods(s);
    }
}

fn act_on_mods(s: &mut State, act: u32) {
    let total = s.menu.mods.len() + 1;
    let at = s.menu.cursor[MODS_PAGE].min(total.saturating_sub(1));
    s.menu.note = None;
    let is_ar = larp_core::i18n::language() == "ar";
    if act & UP != 0 {
        s.menu.cursor[MODS_PAGE] = (at + total - 1) % total;
    } else if act & DOWN != 0 {
        s.menu.cursor[MODS_PAGE] = (at + 1) % total;
    } else if act & (LEFT | PREV_PAGE) != 0 {
        switch_page(s, -1);
        return;
    } else if act & (RIGHT | NEXT_PAGE) != 0 {
        switch_page(s, 1);
        return;
    } else if act & CONFIRM != 0 {
        if at >= s.menu.mods.len() {
            refresh_mods(s);
            s.menu.note = Some(if is_ar {
                format!("تم تحديث القائمة ({} مود)", s.menu.mods.len())
            } else {
                format!("Rescanned mods folder ({} found)", s.menu.mods.len())
            });
        } else {
            let entry = s.menu.mods[at].clone();
            match crate::mods_runtime::toggle_and_run(&entry) {
                Ok(outcome) => {
                    use crate::mods_runtime::ToggleOutcome;
                    s.menu.note = Some(match outcome {
                        ToggleOutcome::LoadedLive => {
                            if is_ar {
                                format!("تم تفعيل وتشغيل {} مباشرة!", entry.name)
                            } else {
                                format!("Enabled & loaded {} live!", entry.file_name)
                            }
                        }
                        ToggleOutcome::StartedLive => {
                            if is_ar {
                                format!("تم تشغيل {} مباشرة الآن!", entry.name)
                            } else {
                                format!("Started {} live now!", entry.file_name)
                            }
                        }
                        ToggleOutcome::ReEnabledLive => {
                            if is_ar {
                                format!("تمت إعادة تفعيل {} (يعمل حالياً)", entry.name)
                            } else {
                                format!("Re-enabled {} (already running live)", entry.file_name)
                            }
                        }
                        ToggleOutcome::EnabledScript => {
                            if is_ar {
                                format!("تم تفعيل سكربت {}", entry.name)
                            } else {
                                format!("Enabled script {} in mods\\", entry.file_name)
                            }
                        }
                        ToggleOutcome::DisabledNow => {
                            if is_ar {
                                format!("تم تعطيل {}", entry.name)
                            } else {
                                format!("Disabled {} (moved to mods\\disabled)", entry.file_name)
                            }
                        }
                        ToggleOutcome::DisabledPendingRestart => {
                            if is_ar {
                                format!("تم تعطيل {} (يُزال عند إعادة التشغيل)", entry.name)
                            } else {
                                format!("Disabled {} (active until game restart)", entry.file_name)
                            }
                        }
                    });
                    refresh_mods(s);
                }
                Err(err) => {
                    s.menu.note = Some(if is_ar {
                        format!("تعذّر تشغيل {}: {err}", entry.name)
                    } else {
                        format!("Mod action failed ({}): {err}", entry.file_name)
                    });
                    refresh_mods(s);
                }
            }
        }
    } else if act & BACK != 0 {
        close(s);
        return;
    }
    let at = s.menu.cursor[MODS_PAGE];
    let top = &mut s.menu.top[MODS_PAGE];
    if at < *top {
        *top = at;
    } else if at >= *top + VISIBLE {
        *top = at + 1 - VISIBLE;
    }
}

fn act_on_tools(s: &mut State, act: u32) {
    let at = s.menu.cursor[TOOLS_PAGE].min(TOOLS_COUNT - 1);
    s.menu.note = None;
    let is_ar = larp_core::i18n::language() == "ar";
    if act & UP != 0 {
        s.menu.cursor[TOOLS_PAGE] = (at + TOOLS_COUNT - 1) % TOOLS_COUNT;
    } else if act & DOWN != 0 {
        s.menu.cursor[TOOLS_PAGE] = (at + 1) % TOOLS_COUNT;
    } else if act & (LEFT | PREV_PAGE) != 0 {
        if at == 6 && (act & LEFT != 0) && (act & PREV_PAGE == 0) {
            let next = crate::modules::gameinput::adjust_mouse_sensitivity(1.0 / 1.15);
            s.menu.note = Some(if is_ar {
                format!("تم ضبط حساسية الماوس: {next:.2}")
            } else {
                format!("Mouse sensitivity updated: {next:.2}x")
            });
            return;
        }
        switch_page(s, -1);
        return;
    } else if act & (RIGHT | NEXT_PAGE) != 0 {
        if at == 6 && (act & RIGHT != 0) && (act & NEXT_PAGE == 0) {
            let next = crate::modules::gameinput::adjust_mouse_sensitivity(1.15);
            s.menu.note = Some(if is_ar {
                format!("تم ضبط حساسية الماوس: {next:.2}")
            } else {
                format!("Mouse sensitivity updated: {next:.2}x")
            });
            return;
        }
        switch_page(s, 1);
        return;
    } else if act & CONFIRM != 0 {
        match at {
            0 => {
                larp_gpu::overlay::perf::toggle();
                let on = larp_gpu::overlay::perf::is_shown();
                s.menu.note = Some(if is_ar {
                    if on { "تم إظهار عداد الأداء والإطارات" } else { "تم إخفاء عداد الأداء والإطارات" }.to_owned()
                } else {
                    if on { "Performance HUD shown (F3)" } else { "Performance HUD hidden (F3)" }.to_owned()
                });
            }
            1 => {
                larp_gpu::overlay::bench::toggle();
                let on = larp_gpu::overlay::bench::is_active();
                s.menu.note = Some(if is_ar {
                    if on { "بدأ اختبار الأداء لمدة 30 ثانية" } else { "تم إيقاف/إغلاق اختبار الأداء" }.to_owned()
                } else {
                    if on { "30s Benchmark started (F6)" } else { "Benchmark stopped / dismissed (F6)" }.to_owned()
                });
            }
            2 => {
                if let Some(o) = s.opts.iter().position(|o| o.def.target == Target::FirstPerson) {
                    let next = !crate::firstperson::on();
                    change(s, o, Some(usize::from(next)));
                    s.menu.note = Some(if is_ar {
                        if next { "تم تفعيل منظور الشخص الأول" } else { "تم إيقاف منظور الشخص الأول" }.to_owned()
                    } else {
                        if next { "First-person camera enabled (F7)" } else { "First-person camera disabled (F7)" }.to_owned()
                    });
                }
            }
            3 => {
                let _ = crate::mousehook::toggle_vehicle_auto_center();
                let disabled = crate::mousehook::vehicle_auto_center_disabled();
                s.menu.note = Some(if is_ar {
                    if disabled { "تم إيقاف التوسيط التلقائي لكاميرا السيارة" } else { "تم تفعيل التوسيط التلقائي لكاميرا السيارة" }.to_owned()
                } else {
                    if disabled { "Vehicle camera auto-center disabled (F8)" } else { "Vehicle camera auto-center enabled (F8)" }.to_owned()
                });
            }
            4 => {
                reset_frame("Unified Hub");
                s.menu.note = Some(if is_ar {
                    "جارٍ إعادة ضبط العرض البصري والإضاءة..."
                } else {
                    "Visual frame reset triggered (F9)"
                }.to_owned());
            }
            5 => {
                let locked = crate::modules::gameinput::toggle_user_mouse_capture_current();
                s.menu.note = Some(if is_ar {
                    if locked { "تم قفل مؤشر الماوس داخل اللعبة" } else { "تم تحرير مؤشر الماوس" }.to_owned()
                } else {
                    if locked { "Mouse cursor locked to game (F11)" } else { "Mouse cursor unlocked (F11)" }.to_owned()
                });
            }
            6 => {
                let next = crate::modules::gameinput::adjust_mouse_sensitivity(1.15);
                s.menu.note = Some(if is_ar {
                    format!("تم رفع حساسية الماوس إلى {next:.2}")
                } else {
                    format!("Mouse sensitivity increased to {next:.2}x (Left/Right adjusts)")
                });
            }
            _ => {}
        }
    } else if act & BACK != 0 {
        close(s);
        return;
    }
}

fn act_on(s: &mut State, act: u32) {
    let page = s.menu.page;
    if page == MODS_PAGE {
        act_on_mods(s, act);
        return;
    }
    if page == TOOLS_PAGE {
        act_on_tools(s, act);
        return;
    }
    let list = on_page(s, page);
    if list.is_empty() {
        if act & (LEFT | PREV_PAGE) != 0 {
            switch_page(s, -1);
        } else if act & (RIGHT | NEXT_PAGE) != 0 {
            switch_page(s, 1);
        } else if act & BACK != 0 {
            close(s);
        }
        return;
    }
    let at = s.menu.cursor[page].min(list.len().saturating_sub(1));
    s.menu.cursor[page] = at;
    let o = list[at];
    s.menu.note = None;
    if let Some(e) = s.menu.edit {
        let n = s.opts[o].def.choices.len() + 1;
        if act & (UP | LEFT) != 0 {
            s.menu.edit = Some((e + n - 1) % n);
        } else if act & (DOWN | RIGHT) != 0 {
            s.menu.edit = Some((e + 1) % n);
        } else if act & CONFIRM != 0 {
            s.menu.edit = None;
            change(s, o, pick(e));
        } else if act & BACK != 0 {
            s.menu.edit = None;
        }
        return;
    }
    if act & UP != 0 {
        s.menu.cursor[page] = (at + list.len() - 1) % list.len();
    } else if act & DOWN != 0 {
        s.menu.cursor[page] = (at + 1) % list.len();
    } else if act & (LEFT | PREV_PAGE) != 0 {
        switch_page(s, -1);
        return;
    } else if act & (RIGHT | NEXT_PAGE) != 0 {
        switch_page(s, 1);
        return;
    } else if act & CONFIRM != 0 {
        s.menu.edit = Some(index(s.opts[o].wanted));
    } else if act & BACK != 0 {
        close(s);
        return;
    }
    let at = s.menu.cursor[page];
    let top = &mut s.menu.top[page];
    if at < *top {
        *top = at;
    } else if at >= *top + VISIBLE {
        *top = at + 1 - VISIBLE;
    }
}

/// The file's value of option `o` becomes `to`: written to the file at
/// once, and given to the title at once or at the next start.
fn change(s: &mut State, o: usize, to: Pick) {
    let opt = &mut s.opts[o];
    if opt.wanted == to {
        return;
    }
    let (was, def) = (opt.text(opt.wanted), opt.def);
    opt.wanted = to;
    let text = to.map_or("default", |i| def.choices[i].text);
    s.file.set(def.key, text, def.page);
    let saved = match save(&s.path, &s.file.text()) {
        Ok(()) => format!("written to {}", s.path.display()),
        Err(e) => format!("not written to {} ({e})", s.path.display()),
    };
    let opt = &mut s.opts[o];
    let when = match opt.when(s.live) {
        w @ (When::Now | When::Reset) if !def.target.in_block() => {
            opt.running = to;
            super::ours(def.target, to.map(|i| def.choices[i].value));
            if w == When::Now { "at once, by the layer" } else { "at the title's frame reset, which the layer asks for" }
                .to_owned()
        }
        w @ (When::Now | When::Reset) => {
            opt.queued = Some(to);
            QUEUED.store(true, std::sync::atomic::Ordering::Release);
            if w == When::Now { "at once" } else { "at once, by the title's frame reset" }.to_owned()
        }
        When::Start(why) => format!("at the next start ({why})"),
    };
    println!(
        "settings       menu: {} {} -> {}, {when}; {saved}",
        def.key,
        was,
        opt.text(to)
    );
    if def.target == Target::Upscaler
        && s.live
        && let Some(taa) = s.opts.iter_mut().find(|opt| opt.def.key == "taa")
        && taa.wanted.is_none()
        && taa.running.is_none()
        && taa.env.is_none()
    {
        taa.queued = Some(None);
        QUEUED.store(true, std::sync::atomic::Ordering::Release);
    }
}

/// Words / characters of `text` in lines of at most `width` display columns.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = vec![String::new()];
    let mut col = 0usize;
    let mut is_first_word = true;
    for word in text.split_whitespace() {
        let word_w = larp_core::i18n::display_width(word);
        let need_space = usize::from(!is_first_word && col > 0);
        if col > 0 && col + need_space + word_w <= width {
            let line = lines.last_mut().expect("one line at least");
            if need_space > 0 {
                line.push(' ');
                col += 1;
            }
            line.push_str(word);
            col += word_w;
        } else if word_w <= width {
            if col > 0 {
                lines.push(String::new());
            }
            let line = lines.last_mut().expect("one line at least");
            line.push_str(word);
            col = word_w;
        } else {
            if col > 0 && need_space > 0 {
                let first_cw = word.chars().next().map_or(1, larp_core::i18n::char_width);
                if col + 1 + first_cw <= width {
                    lines.last_mut().expect("one line at least").push(' ');
                    col += 1;
                } else {
                    lines.push(String::new());
                    col = 0;
                }
            }
            for ch in word.chars() {
                let cw = larp_core::i18n::char_width(ch);
                if col > 0 && col + cw > width {
                    lines.push(String::new());
                    col = 0;
                }
                lines.last_mut().expect("one line at least").push(ch);
                col += cw;
            }
        }
        is_first_word = false;
    }
    lines
}

fn span(column: u16, text: impl Into<String>, tone: Tone) -> Span {
    Span {
        column,
        text: text.into(),
        tone,
    }
}

fn row(band: Band, spans: Vec<Span>) -> Row {
    Row { band, spans }
}

fn rule() -> Row {
    row(Band::Rule, Vec::new())
}

fn curated_label(def: &larp_game::settings::Setting, is_ar: bool) -> String {
    if is_ar {
        let ar = match def.key {
            "frame_rate" => Some("حد الإطارات"),
            "upscaler" => Some("محرك رفع الدقة"),
            "upscaler_mode" => Some("جودة رفع الدقة"),
            "frame_generation" => Some("توليد الإطارات"),
            "frame_generator" => Some("محرك توليد الإطارات"),
            "upscaler_sharpening" => Some("حدة الصورة"),
            "antilag2" => Some("تقليل التأخير"),
            "reflex" => Some("تقليل التأخير (إنفيديا)"),
            "neural_rendering" => Some("التصيير العصبي (DLSS 5)"),
            "neural_rendering_scale" => Some("دقة عمل DLSS 5"),
            "neural_rendering_style" => Some("نمط DLSS 5 البصري"),
            "neural_rendering_intensity" => Some("قوة تأثير DLSS 5"),
            "neural_rendering_structure" => Some("تفاصيل الخامات الدقيقة"),
            "neural_rendering_tone" => Some("الإضاءة والتباين الديناميكي"),
            "neural_rendering_skin" => Some("حماية نعومة البشرة"),
            "exposure" => Some("السطوع والتعريض"),
            "gamma" => Some("مستوى الإضاءة"),
            "borderless" => Some("ملء الشاشة بلا حدود"),
            "language" => Some("لغة الواجهة"),
            "vrs_enabled" => Some("التظليل المتغير السريع"),
            "texture_detail" => Some("دقة الخامات"),
            "motion_blur" => Some("ضبابية الحركة"),
            "taa" => Some("تنعيم الحواف المؤقت"),
            "rt_directional_shadows" => Some("ظلال الشمس (تتبع أشعة)"),
            "rt_local_shadows" => Some("الظلال القريبة (تتبع أشعة)"),
            "rt_dynamic_shadows" => Some("الظلال المتحركة (تتبع أشعة)"),
            "directional_shadow_quality" => Some("جودة ظلال الشمس"),
            "shadow_soft_shadows" => Some("نعومة الظلال"),
            "reflection_quality" => Some("جودة الانعكاسات"),
            "global_illumination_quality" => Some("الإضاءة الشاملة"),
            "volumetrics_quality" => Some("الضباب والحجميات"),
            "water_quality" => Some("جودة المياه"),
            "lod_scale" => Some("مدى تفاصيل العالم"),
            _ => None,
        };
        if let Some(s) = ar {
            return s.to_owned();
        }
    }
    let key = format!("setting.{}.label", def.key);
    larp_core::i18n::lookup(&key).unwrap_or(def.label).to_owned()
}

fn setting_about(def: &larp_game::settings::Setting) -> &str {
    let key = format!("setting.{}.about", def.key);
    larp_core::i18n::lookup(&key).unwrap_or(def.about)
}

fn when_badge(when: When, is_ar: bool) -> (&'static str, Tone) {
    match when {
        When::Now => (if is_ar { "فوري" } else { "LIVE" }, Tone::Now),
        When::Reset => (if is_ar { "تحديث فوري" } else { "LIVE RESET" }, Tone::Now),
        When::Start(_) => (if is_ar { "عند الإعادة" } else { "RESTART" }, Tone::Later),
    }
}

/// Renders Tab 3 (`Mods` / `المودات`): live toggle & execution of `.dll`/`.asi`/`.luau` mods.
fn show_mods(s: &State, mut rows: Vec<Row>, is_ar: bool) {
    let total = s.menu.mods.len() + 1;
    let at = s.menu.cursor[MODS_PAGE].min(total.saturating_sub(1));
    let top = s.menu.top[MODS_PAGE];
    let sub = if is_ar {
        "تفعيل وتشغيل مودات اللعبة مباشرة بدون إعادة تشغيل"
    } else {
        "Live Mods Manager — enable, disable & execute .dll / .asi / .luau mods on the fly"
    };
    rows.push(row(
        Band::Plain,
        vec![
            span(1, sub, Tone::Dim),
            span(COLUMNS - 7, format!("{}/{}", at + 1, total), Tone::Dim),
        ],
    ));
    rows.push(rule());
    for slot in 0..VISIBLE {
        let idx = top + slot;
        let selected = idx == at;
        let prefix = if selected { "> " } else { "  " };
        if idx < s.menu.mods.len() {
            let m = &s.menu.mods[idx];
            let label_tone = if selected { Tone::Heading } else { Tone::Text };
            let mut name = m.file_name.clone();
            if name.chars().count() > 32 {
                name = format!("{}...", name.chars().take(29).collect::<String>());
            }
            let kind = match m.ext.as_str() {
                "dll" => "DLL",
                "asi" => "ASI",
                _ => "LUAU",
            };
            let (status_txt, status_tone) = match (m.enabled_on_disk, m.loaded_in_mem, m.is_native_plugin()) {
                (true, true, true) => (if is_ar { "يعمل الآن" } else { "LIVE" }, Tone::Now),
                (true, false, true) => (if is_ar { "جاهز للتشغيل" } else { "READY (RUN)" }, Tone::Value),
                (true, _, false) => (if is_ar { "مفعّل (سكربت)" } else { "ON (SCRIPT)" }, Tone::Now),
                (false, true, true) => (if is_ar { "معطّل (بعد الإعادة)" } else { "OFF (RESTART)" }, Tone::Fixed),
                (false, _, _) => (if is_ar { "معطّل" } else { "OFF" }, Tone::Later),
            };
            rows.push(row(
                if selected { Band::Selected } else { Band::Plain },
                vec![
                    span(LABEL_AT, format!("{prefix}{name}"), label_tone),
                    span(VALUE_AT + 4, format!("[{kind}]"), Tone::Dim),
                    span(BADGE_AT - 4, status_txt, status_tone),
                ],
            ));
        } else if idx == s.menu.mods.len() {
            let label = if is_ar {
                format!("{prefix}تحديث مجلد المودات (فحص الملفات الجديدة)")
            } else {
                format!("{prefix}Rescan mods\\ folder (detect new files)")
            };
            rows.push(row(
                if selected { Band::Selected } else { Band::Plain },
                vec![
                    span(LABEL_AT, label, if selected { Tone::Heading } else { Tone::Value }),
                    span(BADGE_AT - 4, if is_ar { "تحديث" } else { "RESCAN" }, Tone::Value),
                ],
            ));
        } else {
            rows.push(row(Band::Plain, Vec::new()));
        }
    }
    rows.push(rule());
    let desc = if at < s.menu.mods.len() {
        let m = &s.menu.mods[at];
        if is_ar {
            if !m.enabled_on_disk {
                format!("اضغط Enter لتفعيل وتشغيل {} فوراً داخل اللعبة.", m.name)
            } else if m.is_native_plugin() && !m.loaded_in_mem {
                format!("اضغط Enter لتحميل وتشغيل {} في الذاكرة الآن.", m.name)
            } else {
                format!("اضغط Enter لتعطيل {} ونقله إلى مجلد disabled.", m.name)
            }
        } else if !m.enabled_on_disk {
            format!("Press Enter to enable & run {} live inside the game.", m.file_name)
        } else if m.is_native_plugin() && !m.loaded_in_mem {
            format!("Press Enter to load & run {} live into memory right now.", m.file_name)
        } else {
            format!("Press Enter to disable {} (moves to mods\\disabled\\).", m.file_name)
        }
    } else if is_ar {
        "أعد فحص مجلد المودات لاكتشاف أي ملفات .dll أو .asi أو .luau أُضيفت أثناء اللعب.".to_owned()
    } else {
        "Re-scan mods\\ and mods\\disabled\\ to pick up newly dropped .dll / .asi / .luau mods.".to_owned()
    };
    let mut about = wrap(&desc, (COLUMNS - 2) as usize);
    about.resize(ABOUT_ROWS, String::new());
    for line in about.into_iter().take(ABOUT_ROWS) {
        rows.push(row(Band::Plain, vec![span(1, line, Tone::Text)]));
    }
    let addons = crate::mods_runtime::active_addons_summary(is_ar);
    rows.push(row(Band::Plain, vec![span(1, addons, Tone::Value)]));
    let note = s.menu.note.clone().unwrap_or_else(|| {
        if is_ar {
            format!("عدد المودات المكتشفة: {}", s.menu.mods.len())
        } else {
            format!("Mods folder: {}", crate::mods_runtime::primary_mods_dir().display())
        }
    });
    rows.push(row(Band::Plain, vec![span(1, note, Tone::Now)]));
    rows.push(rule());
    let hints = if is_ar {
        "الأسهم: تنقل  ·  Enter: تشغيل/تعطيل  ·  Tab: تبديل التبويب  ·  F10/Esc: إغلاق"
    } else {
        "Arrows: Move  ·  Enter: Enable/Run/Disable  ·  Tab: Switch Tab  ·  F10/Esc: Close"
    };
    rows.push(row(Band::Plain, vec![span(1, hints, Tone::Dim)]));
    overlay::show(Panel { columns: COLUMNS, rows });
}

/// Renders Tab 4 (`Tools` / `الأدوات`): every F-key action consolidated into one menu.
fn show_tools(s: &State, mut rows: Vec<Row>, is_ar: bool) {
    let at = s.menu.cursor[TOOLS_PAGE].min(TOOLS_COUNT - 1);
    let sub = if is_ar {
        "جميع اختصارات اللعب السريعة (F3–F11) مجمّعة في مكان واحد"
    } else {
        "All In-Game Utilities (F3–F11) unified under one button — press Enter to run"
    };
    rows.push(row(
        Band::Plain,
        vec![
            span(1, sub, Tone::Dim),
            span(COLUMNS - 7, format!("{}/{}", at + 1, TOOLS_COUNT), Tone::Dim),
        ],
    ));
    rows.push(rule());

    let perf_on = larp_gpu::overlay::perf::is_shown();
    let bench_on = larp_gpu::overlay::bench::is_active();
    let fp_on = crate::firstperson::on();
    let auto_center_on = !crate::mousehook::vehicle_auto_center_disabled();
    let mouse_locked = crate::modules::gameinput::user_mouse_capture_enabled();
    let sens = crate::modules::gameinput::current_mouse_sensitivity();

    let items: [(String, String, Tone, &str, String); TOOLS_COUNT] = [
        (
            if is_ar { "عداد الأداء والإطارات (F3)".into() } else { "Performance & FPS HUD (F3)".into() },
            if perf_on { if is_ar { "ظاهر" } else { "ON" } } else { if is_ar { "مخفي" } else { "OFF" } }.into(),
            if perf_on { Tone::Now } else { Tone::Dim },
            if is_ar { "تبديل" } else { "TOGGLE" },
            if is_ar {
                "إظهار أو إخفاء شريط الإطارات وذاكرة البطاقة واستهلاك المعالج في أعلى الشاشة.".into()
            } else {
                "Show or hide the live FPS, frame-time graph, VRAM and CPU overlay in the corner.".into()
            },
        ),
        (
            if is_ar { "اختبار الأداء السريع 30 ثانية (F6)".into() } else { "30-Second FPS Benchmark (F6)".into() },
            if bench_on { if is_ar { "قيد القياس" } else { "RUNNING" } } else { if is_ar { "جاهز" } else { "READY" } }.into(),
            if bench_on { Tone::Fixed } else { Tone::Value },
            if bench_on { if is_ar { "إيقاف" } else { "STOP" } } else { if is_ar { "بدء" } else { "START" } },
            if is_ar {
                "قياس متوسط الإطارات و1% المنخفضة وحفظ تقرير مفصّل في مجلد السجلات.".into()
            } else {
                "Run a 30s live benchmark (Avg, 1% Low, P95, Peak VRAM) and save a report to logs\\.".into()
            },
        ),
        (
            if is_ar { "منظور الشخص الأول (F7)".into() } else { "First-Person Camera (F7)".into() },
            if fp_on { if is_ar { "مفعّل" } else { "ON" } } else { if is_ar { "معطّل" } else { "OFF" } }.into(),
            if fp_on { Tone::Now } else { Tone::Dim },
            if is_ar { "فوري" } else { "LIVE" },
            if is_ar {
                "التبديل الفوري إلى منظور الشخص الأول سيراً على الأقدام وأثناء القيادة.".into()
            } else {
                "Toggle live first-person view while walking and driving.".into()
            },
        ),
        (
            if is_ar { "توسيط كاميرا السيارة تلقائياً (F8)".into() } else { "Vehicle Camera Auto-Center (F8)".into() },
            if auto_center_on { if is_ar { "مفعّل" } else { "ON" } } else { if is_ar { "معطّل" } else { "OFF" } }.into(),
            if auto_center_on { Tone::Now } else { Tone::Dim },
            if is_ar { "فوري" } else { "LIVE" },
            if is_ar {
                "تعطيل أو تفعيل رجوع الكاميرا التلقائي خلف السيارة عند التحريك بالماوس.".into()
            } else {
                "Enable or disable automatic camera recentering while driving with mouse look.".into()
            },
        ),
        (
            if is_ar { "إعادة ضبط الإضاءة والظلال (F9)".into() } else { "Visual Frame & Shadow Reset (F9)".into() },
            if is_ar { "جاهز" } else { "READY" }.into(),
            Tone::Value,
            if is_ar { "تشغيل" } else { "RUN" },
            if is_ar {
                "إعادة تهيئة فورية لإطار العرض لإصلاح أي وميض لحظي في الظلال أو الإضاءة.".into()
            } else {
                "Trigger an instant renderer frame reset to clear any transient shadow or lighting flicker.".into()
            },
        ),
        (
            if is_ar { "قفل مؤشر الماوس في النافذة (F11)".into() } else { "Mouse Cursor Lock (F11)".into() },
            if mouse_locked { if is_ar { "مقفول" } else { "LOCKED" } } else { if is_ar { "حر" } else { "FREE" } }.into(),
            if mouse_locked { Tone::Now } else { Tone::Fixed },
            if is_ar { "تبديل" } else { "TOGGLE" },
            if is_ar {
                "قفل مؤشر الماوس للتحكم بالكاميرا أو تحريره للتنقل خارج نافذة اللعبة.".into()
            } else {
                "Lock or release mouse capture inside the game window.".into()
            },
        ),
        (
            if is_ar { "حساسية الماوس (الأسهم يمين/يسار)".into() } else { "Mouse Sensitivity (Left / Right)".into() },
            format!("< {sens:.2}x >"),
            Tone::Value,
            if is_ar { "فوري" } else { "LIVE" },
            if is_ar {
                "اضغط يمين أو يسار لتعديل سرعة دوران الكاميرا بالماوس وحفظها فوراً.".into()
            } else {
                "Press Left / Right (or [ / ] in-game) to tune mouse camera sensitivity live.".into()
            },
        ),
    ];

    for slot in 0..VISIBLE {
        if let Some((label, val, val_tone, badge, _)) = items.get(slot) {
            let selected = slot == at;
            let prefix = if selected { "> " } else { "  " };
            rows.push(row(
                if selected { Band::Selected } else { Band::Plain },
                vec![
                    span(LABEL_AT, format!("{prefix}{label}"), if selected { Tone::Heading } else { Tone::Text }),
                    span(VALUE_AT + 4, val.clone(), *val_tone),
                    span(BADGE_AT, *badge, Tone::Dim),
                ],
            ));
        } else {
            rows.push(row(Band::Plain, Vec::new()));
        }
    }

    rows.push(rule());
    let mut about = wrap(&items[at].4, (COLUMNS - 2) as usize);
    about.resize(ABOUT_ROWS, String::new());
    for line in about.into_iter().take(ABOUT_ROWS) {
        rows.push(row(Band::Plain, vec![span(1, line, Tone::Text)]));
    }
    let gpu_line = match larp_gpu::adapter_vendor() {
        Some(VENDOR_AMD) => if is_ar { "بطاقة AMD · عرض الخيارات المتوافقة فقط" } else { "AMD Radeon · showing live AMD-compatible controls only" },
        Some(VENDOR_NVIDIA) => if is_ar { "بطاقة NVIDIA · عرض الخيارات المتوافقة فقط" } else { "NVIDIA RTX · showing live NVIDIA-compatible controls only" },
        Some(VENDOR_INTEL) => if is_ar { "بطاقة Intel · عرض الخيارات المتوافقة فقط" } else { "Intel Arc · showing live Intel-compatible controls only" },
        _ => if is_ar { "جميع الأدوات تعمل مباشرة بدون إعادة تشغيل" } else { "All tools apply immediately without restarting" },
    };
    rows.push(row(Band::Plain, vec![span(1, gpu_line, Tone::Value)]));
    let note = s.menu.note.clone().unwrap_or_default();
    rows.push(row(Band::Plain, vec![span(1, note, Tone::Now)]));
    rows.push(rule());
    let hints = if is_ar {
        "الأسهم: تنقل  ·  Enter: تنفيذ/تبديل  ·  Tab: تبديل التبويب  ·  F10/Esc: إغلاق"
    } else {
        "Arrows: Move  ·  Enter: Toggle/Run  ·  Tab: Switch Tab  ·  F10/Esc: Close"
    };
    rows.push(row(Band::Plain, vec![span(1, hints, Tone::Dim)]));
    overlay::show(Panel { columns: COLUMNS, rows });
}

/// Renders the Unified 1-Button In-Game Hub panel for the next present.
fn show(s: &State) {
    let page = s.menu.page;
    let is_ar = larp_core::i18n::language() == "ar";
    let mut rows = Vec::new();
    let header_title = if is_ar { "مركز التحكم السريع" } else { "VICE CITY · HUB" };
    let mut title = vec![span(1, header_title, Tone::Heading)];
    let page_names: [&str; PAGE_COUNT] = if is_ar {
        ["العرض", "الرسوميات", "DLSS 5", "المودات", "الأدوات"]
    } else {
        ["Display", "Graphics", "DLSS 5", "Mods", "Tools"]
    };
    let tabs_width: u16 = page_names
        .iter()
        .map(|name| larp_core::i18n::display_width(name) as u16 + 4)
        .sum();
    let mut column = (COLUMNS - 2).saturating_sub(tabs_width);
    for (i, name) in page_names.iter().enumerate() {
        let tone = if i == page { Tone::Value } else { Tone::Dim };
        let text = if i == page {
            format!("[{name}]")
        } else {
            format!(" {name} ")
        };
        let width = larp_core::i18n::display_width(&text) as u16 + 2;
        title.push(span(column, text, tone));
        column += width;
    }
    rows.push(row(Band::Title, title));

    if page == MODS_PAGE {
        show_mods(s, rows, is_ar);
        return;
    }
    if page == TOOLS_PAGE {
        show_tools(s, rows, is_ar);
        return;
    }

    let list = on_page(s, page);
    let at = s.menu.cursor[page].min(list.len().saturating_sub(1));
    let top = s.menu.top[page].min(at);
    let sub = match (page, is_ar) {
        (DISPLAY_PAGE, true) => "إعدادات العرض والأداء القابلة للتعديل الفوري فقط",
        (DISPLAY_PAGE, false) => "Live-editable Display, Upscaler & Frame Gen settings for your GPU",
        (DLSS5_PAGE, true) => "إعدادات DLSS 5 المباشرة (F5) — NGX على RTX أو dlss5nr على AMD (مع بديل فلتر خفيف)",
        (DLSS5_PAGE, false) => "DLSS 5 Neural Rendering (F5) — RTX NGX, AMD dlss5nr, or shader fallback",
        (_, true) => "أهم إعدادات الرسوميات وتتبع الأشعة القابلة للتعديل الفوري",
        (_, false) => "Curated high-impact Graphics & Ray Tracing controls (live editable)",
    };
    let counter = if list.is_empty() {
        "0/0".to_owned()
    } else {
        format!("{}/{}", at + 1, list.len())
    };
    rows.push(row(
        Band::Plain,
        vec![span(1, sub, Tone::Dim), span(COLUMNS - 7, counter, Tone::Dim)],
    ));
    rows.push(rule());

    if list.is_empty() {
        let empty = if is_ar {
            "جميع إعدادات هذا القسم مقفلة من متغيرات التشغيل — عدّلها من اللانشر."
        } else {
            "All options in this tab are locked by custom launch flags."
        };
        rows.push(row(Band::Plain, vec![span(LABEL_AT, empty, Tone::Dim)]));
        for _ in 1..VISIBLE {
            rows.push(row(Band::Plain, Vec::new()));
        }
    } else {
        for slot in 0..VISIBLE {
            let Some(&o) = list.get(top + slot) else {
                rows.push(row(Band::Plain, Vec::new()));
                continue;
            };
            let opt = &s.opts[o];
            let selected = top + slot == at;
            let prefix = if selected { "> " } else { "  " };
            let label = format!("{prefix}{}", curated_label(opt.def, is_ar));
            let label_tone = if selected { Tone::Heading } else { Tone::Text };
            let val = match s.menu.edit.filter(|_| selected) {
                Some(e) => format!("< {} >", opt.display_text(pick(e))),
                None => opt.display_text(opt.wanted),
            };
            let (badge, badge_tone) = when_badge(opt.when(s.live), is_ar);
            rows.push(row(
                if selected { Band::Selected } else { Band::Plain },
                vec![
                    span(LABEL_AT, label, label_tone),
                    span(VALUE_AT, val, Tone::Value),
                    span(BADGE_AT, badge, badge_tone),
                ],
            ));
        }
    }

    rows.push(rule());
    let selected = list.get(at).map(|&o| &s.opts[o]);
    let mut about = selected.map_or_else(Vec::new, |o| wrap(setting_about(o.def), (COLUMNS - 2) as usize));
    about.resize(ABOUT_ROWS, String::new());
    for line in about.into_iter().take(ABOUT_ROWS) {
        rows.push(row(Band::Plain, vec![span(1, line, Tone::Text)]));
    }
    let (effect, effect_tone, state_line) = match selected {
        Some(o) => {
            let when = o.when(s.live);
            let tone = if matches!(when, When::Now | When::Reset) {
                Tone::Now
            } else {
                Tone::Later
            };
            let running = super::ours_status(o.def.target);
            (file::when_localized(when), tone, running)
        }
        None => (String::new(), Tone::Dim, String::new()),
    };
    let mut effect_lines = wrap(&effect, (COLUMNS - 2) as usize);
    effect_lines.resize(EFFECT_ROWS, String::new());
    for line in effect_lines.into_iter().take(EFFECT_ROWS) {
        rows.push(row(Band::Plain, vec![span(1, line, effect_tone)]));
    }
    let status_line = s.menu.note.clone().unwrap_or(state_line);
    rows.push(row(Band::Plain, vec![span(1, status_line, Tone::Value)]));
    rows.push(rule());
    let hints = if s.menu.edit.is_some() {
        if is_ar {
            "يمين/يسار: اختيار القيمة  ·  Enter: تطبيق فوري  ·  Esc: إلغاء"
        } else {
            "Left/Right: Pick Value  ·  Enter: Apply Live  ·  Esc: Cancel"
        }
    } else if is_ar {
        "الأسهم: تنقل  ·  Enter: تعديل  ·  يمين/يسار أو Tab: تبويب  ·  F10/Esc: إغلاق"
    } else {
        "Up/Down: Move  ·  Enter: Edit  ·  Left/Right or Tab: Switch Tab  ·  F10/Esc: Close"
    };
    rows.push(row(Band::Plain, vec![span(1, hints, Tone::Dim)]));
    overlay::show(Panel { columns: COLUMNS, rows });
}

#[cfg(test)]
mod tests {
    use super::*;
    use larp_game::settings::SETTINGS;

    #[test]
    fn curated_keys_exist_and_exclude_dead_untested_clutter() {
        for &k in DISPLAY_KEYS.iter().chain(GRAPHICS_KEYS.iter()).chain(DLSS5_KEYS.iter()) {
            assert!(
                SETTINGS.iter().any(|s| s.key == k),
                "curated hub key '{k}' missing from SETTINGS"
            );
        }
        for dead in ["resolution", "desired_fps", "graphics_quality_preset", "map_msaa", "fur_display_quality"] {
            assert!(!DISPLAY_KEYS.contains(&dead), "unexpected clutter '{dead}' in DISPLAY_KEYS");
            assert!(!GRAPHICS_KEYS.contains(&dead), "unexpected clutter '{dead}' in GRAPHICS_KEYS");
        }
    }

    #[test]
    fn vendor_filter_allows_cross_vendor_dlss5_and_hides_wrong_latency_api() {
        // On AMD: Anti-Lag 2 & cross-vendor DLSS 5 visible; NVIDIA-only Reflex hidden.
        assert!(vendor_supports_key("antilag2", Some(VENDOR_AMD)));
        assert!(!vendor_supports_key("reflex", Some(VENDOR_AMD)));
        assert!(vendor_supports_key("neural_rendering", Some(VENDOR_AMD)));
        assert!(vendor_supports_key("neural_rendering_scale", Some(VENDOR_AMD)));
        assert!(vendor_supports_key("neural_rendering_style", Some(VENDOR_AMD)));
        assert!(vendor_supports_key("neural_rendering_intensity", Some(VENDOR_AMD)));

        // On NVIDIA: Reflex & DLSS 5 visible; AMD Anti-Lag 2 hidden.
        assert!(vendor_supports_key("reflex", Some(VENDOR_NVIDIA)));
        assert!(vendor_supports_key("neural_rendering", Some(VENDOR_NVIDIA)));
        assert!(vendor_supports_key("neural_rendering_style", Some(VENDOR_NVIDIA)));
        assert!(!vendor_supports_key("antilag2", Some(VENDOR_NVIDIA)));
    }
}
