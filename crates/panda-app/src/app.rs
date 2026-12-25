//! The iced program: state, messages, and the bridge to the core session.
//!
//! All product logic lives in `panda-core`. This file only does the three
//! things a front end must do — translate core messages into core effects,
//! execute the effects that are not state changes, and paint the result.

use std::borrow::Cow;
use std::path::PathBuf;

use iced::time::{Duration, Instant};
use iced::widget::{
    button, container, mouse_area, row, text, text_input, Column, Row, Space, Stack,
};
use iced::window;
use iced::{
    Alignment, Element, Font, Length, Padding, Size, Subscription, Task, Theme,
};

use panda_core::brand;
use panda_core::chrome;
use panda_core::custom;
use panda_core::kernel;
use panda_core::model::{
    JobKind, NoticeTimeout, Section, SettingsGroup, ThemeMode, ToastKind,
};
use panda_core::motion::{self, box_fill, box_rise, head_box, rail_width};
use panda_core::os;
use panda_core::paths;
use panda_core::process;
use panda_core::qemu;
use panda_core::session::{
    Dialog, Effect, Message as Core, Screen, Session, Toast, UpdateTip,
};
use panda_core::tokens::metrics;

use crate::dialog;
use crate::icons::{self, Glyph};
use crate::pages;
use crate::runner;
use crate::style::{self, Kind};
use crate::theme::{self, Skin};
use crate::widgets;

/// Everything the window can be told.
#[derive(Debug, Clone)]
pub enum App {
    /// The window handle, so chrome actions have something to act on.
    Window(Option<window::Id>),
    /// Start dragging the window from the title bar.
    Drag,
    /// A message for the shared state machine.
    Session(Core),
    /// The update tab was clicked. It bypasses `Message` because deciding what
    /// to offer needs to read the current state, not just react to a click.
    OpenUpdate,
    /// The ISO page asked for the native save dialog. The result comes back as
    /// `IsoOutput`, because a picker is the one interaction that produces a
    /// value rather than an effect.
    BrowseIso,
    /// The destination picker came back.
    IsoOutput(Option<PathBuf>),
    /// One frame has been presented. The only message the animation needs.
    Tick(Instant),
    /// A settings tab was picked.
    ///
    /// It is a message of its own rather than a core one: which tab is open is
    /// a view of the page, not a fact about the product, so nothing about it
    /// belongs in the session or in the saved preferences.
    SettingsGroup(SettingsGroup),
    /// An About tab was picked.
    ///
    /// Exactly [`App::SettingsGroup`] one page over, and a message of its own
    /// for the same reason: which half of «关于» is open is a view of the page
    /// rather than a fact about the product.
    AboutTab(pages::AboutTab),
    /// Return to the page the user came from.
    ///
    /// Offered by the page header rather than the sidebar, and only when there
    /// really is an earlier page: the window opens on home, so home never shows
    /// it, and neither does a page reached straight from the sidebar in a
    /// session that has only ever been there.
    Back,
    /// The desktop's own light/dark setting, as last read.
    ///
    /// Only consulted while the appearance is set to 跟随系统, and carrying the
    /// answer as a message is what lets the window notice the user flipping that
    /// switch in another window and crossfade to match, without a second source
    /// of truth for what is on screen.
    SystemTheme(bool),
    /// One step of a confirmation's wait has elapsed.
    ///
    /// The session owns the number — `Confirm::remaining` — and lowers it only
    /// when it is handed [`Core::CountdownTick`]. Nothing was ever handing it
    /// one, so this message exists to close that gap: see
    /// [`Boot::watch_countdown`].
    Countdown,
    /// One step of a 灵动通知's wait has elapsed.
    ///
    /// Like [`App::Countdown`], and for the same reason: the wait is a clock,
    /// the session has no clock, and what the notice does when the wait runs
    /// out — fold into the rail, or go away — is decided here. See
    /// [`Boot::watch_notice`].
    NoticeTick,
    /// The window saw a device arrive or be removed.
    ///
    /// Raised from [`device_watch`] rather than by the window procedure itself,
    /// which runs on the message thread and may not touch the session. See
    /// `panda_core::chrome`.
    DevicesChanged,
    /// A numeric read-out was clicked: open it for typing.
    ///
    /// A message of its own rather than a core one, like [`App::SettingsGroup`]:
    /// which read-out is open, and what has been typed into it, are views of the
    /// page. The value that comes out the other end *is* a preference, and that
    /// one is sent as [`Core::SetEfiSize`] or [`Core::SetHue`].
    EditNumber(pages::NumberEdit),
    /// A character was typed into the open read-out.
    ///
    /// Note that this does **not** reach the session: the text is held until
    /// [`App::CommitNumber`], so a number on its way to 3072 is never stored at
    /// 3, 30 or 307 — every one of which the core would clamp to 2048 and write
    /// to the settings file.
    TypedNumber(String),
    /// The open read-out was confirmed, by Enter or by the field losing focus.
    ///
    /// Nothing is sent when what was typed does not parse: a field left empty, or
    /// holding letters, leaves the preference exactly as it was and simply
    /// closes. The alternative — treating "no number" as zero — would turn a
    /// stray keystroke into the smallest EFI partition the product will build.
    CommitNumber,
    /// Navigation inside 自定义: its front page, one of the six below it, or
    /// the way out.
    ///
    /// 自定义 hangs off home rather than sitting in the rail — the folded rail
    /// has a test that its seven rows only just fit the smallest window, and an
    /// eighth would push the last one past the bottom edge. So it opens the way
    /// a settings tab does, as a view of the page it hangs off, and every step
    /// inside it is a view change rather than a navigation.
    CustomGo(pages::CustomView),
    /// One of the switches on 自定义 was flipped.
    ///
    /// It carries the row rather than the new value, because the value is what
    /// the switch is *for* — a message that says "make this true" when the row
    /// is already true is a message that can disagree with itself.
    CustomToggle(pages::CustomSwitch),
    /// 输入方案被选了。
    CustomScheme(custom::Scheme),
    /// 深浅被选了。
    CustomShade(custom::Shade),
    /// 开始菜单的色相被拖了。
    CustomHue(f32),
    /// 资源管理器的新窗口样式被选了。
    CustomExplorer(custom::ExplorerStyle),
    /// 任务栏的一处开关。
    CustomTaskbar(pages::TaskbarField),
    /// 一组快捷方式被开或关了。
    CustomTool(usize),
    /// 一份注册表文件改了目标 hive。
    CustomHive(usize, custom::Hive),
    /// 一个驱动包被开或关了。
    CustomDriver(usize),
    /// 启动配置里的一处开关。
    CustomBoot(pages::BootField),
    /// 「保存到内核」: hand the choices to the writer.
    CustomSave,
    /// 「还原默认」 on the 自定义 page.
    CustomReset,
}

/// What the content area is showing.
///
/// Only the *identity* of the view is recorded — never its contents — so that
/// the fade can be restarted when the page changes and left alone when
/// something on the page does. Typing a path or dragging the hue slider must
/// not restart an animation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ViewKey {
    section: Section,
    screen: ScreenKind,
    settings: SettingsGroup,
    about: pages::AboutTab,
    /// 自定义 is a view of its own, and so is every page under it: opening one
    /// has to restart the fade, exactly as changing section does.
    custom: pages::CustomView,
}

/// The four screens, without their contents.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScreenKind {
    Idle,
    Running,
    Done,
    Failed,
}

// --- the one animated value -------------------------------------------------

/// A quantity easing towards a target.
///
/// iced has no transitions: a `Length::Fixed` is simply whatever it is on the
/// current frame. So the rail's 190⇄84px move is interpolated by hand, against
/// the frame clock, which is what the design's `transition: width .18s` does in
/// the browser. The page fade rides on the same clock.
///
/// The approach is exponential rather than a fixed curve: each frame closes a
/// fixed *fraction of the remaining distance* that depends on how long the frame
/// took, so the motion reads the same at 30 and at 144 Hz, and a dropped frame
/// does not stretch the animation.
#[derive(Debug, Clone, Copy)]
struct Ease {
    current: f32,
    target: f32,
    /// How close is close enough to stop, in the units of `current`. The
    /// animated quantities are measured on scales three hundred times apart —
    /// 210px of rail against a fade amount of 0..1 — so one threshold cannot
    /// serve both.
    settled: f32,
    /// Seconds for the gap to close by roughly 95%, /3.
    ///
    /// Per-instance rather than a constant because the palette crossfade is
    /// deliberately slower than the rail: the design moves furniture in 0.18s,
    /// but a whole window changing colour in under a fifth of a second reads as
    /// a flash rather than as a transition.
    tau: f32,
}

/// Seconds for the gap to close by roughly 95%. Three of these is the design's
/// 0.18s, which is where the 0.055 comes from.
const EASE_TAU: f32 = 0.055;

/// The same figure for the light/dark crossfade: about 0.4s end to end.
///
/// The web theme this follows reveals a snapshot of the old page over the new
/// one in 0.3–0.5s; a colour blend has to be given at least as long, because
/// unlike a wipe it has no edge to read the speed from.
const THEME_TAU: f32 = 0.13;

/// Below this many pixels the difference is invisible; snapping avoids an
/// animation that ticks forever asymptotically.
const EASE_SETTLED_PIXELS: f32 = 0.4;

/// The same, for the fade: half a percent of the interface is not visible.
const EASE_SETTLED_AMOUNT: f32 = 0.005;

impl Ease {
    /// A rail width, settled at `at` pixels.
    fn pixels(at: f32) -> Self {
        Self {
            current: at,
            target: at,
            settled: EASE_SETTLED_PIXELS,
            tau: EASE_TAU,
        }
    }

    /// A fade that has not started: nothing visible, on its way to all of it.
    const fn fade_in() -> Self {
        Self {
            current: 0.0,
            target: 1.0,
            settled: EASE_SETTLED_AMOUNT,
            tau: EASE_TAU,
        }
    }

    /// A fade that is already over: the page is simply shown.
    ///
    /// Used when the user has turned animations off. Starting at [`fade_in`]
    /// instead would paint one frame of a completely transparent page before
    /// the first tick of the clock snapped it back, which reads as a flash of
    /// nothing.
    const fn shown() -> Self {
        Self {
            current: 1.0,
            target: 1.0,
            settled: EASE_SETTLED_AMOUNT,
            tau: EASE_TAU,
        }
    }

    /// A 0..1 amount that is not a fade, resting at `at`.
    ///
    /// The threshold is the fade's rather than the rail's, and that is the whole
    /// reason this exists: the fold is an amount, so a 0.4pixel threshold would
    /// call it settled forty per cent of the way into the rail and the animation
    /// would stop there.
    const fn amount(at: f32) -> Self {
        Self {
            current: at,
            target: at,
            settled: EASE_SETTLED_AMOUNT,
            tau: EASE_TAU,
        }
    }

    /// The palette crossfade, resting at the destination.
    ///
    /// `current` is how much of the *new* palette is on screen: `1.0` means the
    /// interface is not blending at all, which is the state it sits in for all
    /// but the third of a second after an appearance change.
    const fn crossfaded() -> Self {
        Self {
            current: 1.0,
            target: 1.0,
            settled: EASE_SETTLED_AMOUNT,
            tau: THEME_TAU,
        }
    }

    fn running(&self) -> bool {
        (self.target - self.current).abs() > self.settled
    }

    /// Starts over from nothing, easing back up to `target`.
    fn restart(&mut self) {
        self.current = 0.0;
    }

    fn step(&mut self, elapsed: f32) {
        if !self.running() {
            self.current = self.target;
            return;
        }

        let fraction = 1.0 - (-elapsed.max(0.0) / self.tau).exp();
        self.current += (self.target - self.current) * fraction;
    }
}

/// How often the clock above is asked for a new value, while it is running.
///
/// One frame at 60 Hz. The easing is exponential rather than a fixed curve, so
/// a late tick simply closes more of the gap instead of stretching the motion.
const TICK: Duration = Duration::from_millis(16);

/// The longest step a single tick is allowed to take, in seconds.
///
/// A tick can be late, and `Ease::step` closes a fraction of the gap that
/// grows with the time it is handed. Handed half a second it hands back
/// `fraction ≈ 1`, so the animation lands on its final value in one step,
/// which is precisely what a snap looks like on screen. Clamping trades that
/// for a motion that briefly runs slower than the design's 0.18s.
///
/// A clock that was *stopped* never gets here: its first frame is one frame
/// long rather than fifty milliseconds, because the gap it would otherwise be
/// handed is idle time and not animation time. See [`Boot::update`].
const MAX_STEP: f32 = 0.05;

/// The frame clock, as a subscription rather than a task.
///
/// This looks like it should be `iced::window::frames()` — iced documents it
/// as producing items "at a rate equal to the refresh rate of the first
/// application window", and that is how the animation was originally driven.
/// It does not work, and the reason is worth recording because the symptom is
/// invisible in a screenshot.
///
/// `frames()` is built on `event::listen_raw` for
/// `core::Event::Window(window::Event::RedrawRequested)`: it *consumes* the
/// window's repaints, it never produces one. A repaint only happens when
/// something asks for it, and in iced 0.13 the only things that ask are:
///
///   * a fresh message reaching `Program::update` (`AboutToWait` →
///     `request_redraw` in `iced_winit`), and
///   * a focused text cursor blinking (`text_input.rs` / `text_editor.rs`,
///     the sole callers of `Shell::request_redraw(NextFrame)`).
///
/// So the intended loop is: repaint → `frames()` yields → a tick message →
/// repaint. It is circular, and it stops dead as soon as one turn is missed —
/// there is no timer underneath to restart it. Measured on the real window,
/// the rail sat at its old width 200ms after the fold was clicked and had
/// snapped to the new one by 400ms, with byte-identical frames in between:
/// the two ends of a `transition: width .18s` and nothing in the middle.
///
/// The wait itself has to be a plain thread sleep, because `iced_futures`'
/// thread-pool backend has no timer of its own
/// (`backend::native::thread_pool::time` is an empty module). What matters is
/// *where* it sleeps.
///
/// It cannot be a task. A task is batched with whatever else `update` hands
/// back, and `Task::batch` is `stream::select_all` — `Runtime::run` spawns the
/// batch as **one** future and polls each child of it on one thread in turn.
/// A sibling that blocks inside its own poll therefore holds the clock up for
/// as long as it blocks, and one of the siblings sleeps for a whole second:
/// raising a dialog arms the confirmation's countdown (`next_countdown_step`)
/// in the same batch as the 16ms tick. The entrance animation then did not
/// begin until the countdown was over. On screen that is a flat, wordless,
/// page-coloured slab standing where the dialog will be for a second, and the
/// fade arriving afterwards — which is what "the dialog has no animation"
/// looks like from outside. It was measured frame by frame before it was
/// understood: the arrival value read 0 at 46ms, still 0 at 917ms, 0.84 at
/// 1153ms. The same batch is returned by the click that opens it, so the two
/// numbers were never independent.
///
/// A subscription is spawned as its own future — [`Tracker::update`] returns
/// one future per recipe and `Runtime::track` spawns each of them — so this
/// sleep is in nobody's way. Dropping the stream when the animation stops is
/// also what ends the thread: the send fails, the loop breaks.
///
/// [`Tracker::update`]: iced::advanced::subscription::Tracker
fn clock() -> Subscription<App> {
    Subscription::run(|| {
        iced::stream::channel(1, |mut output| async move {
            use iced::futures::SinkExt;

            loop {
                std::thread::sleep(TICK);

                if output.send(Instant::now()).await.is_err() {
                    break;
                }
            }
        })
    })
    .map(App::Tick)
}

/// How often the desktop is asked whether it has changed its mind, while the
/// theme is set to follow it.
///
/// There is no notification to subscribe to. Windows broadcasts
/// `WM_SETTINGCHANGE` with `"ImmersiveColorSet"`, but iced owns the window
/// procedure and does not surface it, and the alternative — subclassing the
/// window from `chrome.rs` and passing the flag back through a static — would
/// buy a latency nobody can perceive, since the only thing being watched is a
/// switch the user flips in another window. A second is well under the time it
/// takes to look back at this one. The read is a single registry value.
///
/// The cost is one repaint per poll, because a completed task always produces a
/// message and a message always repaints. It is paid **only** while 跟随系统 is
/// selected — the poll is armed from [`Boot::watch_system`], which declines to
/// re-arm it for the two fixed modes — so a window that has been told what to
/// look like goes back to being completely idle.
const SYSTEM_POLL: Duration = Duration::from_millis(1_000);

/// Schedules the next desktop-appearance check.
///
/// A one-shot that re-arms from [`Boot::update`], for the same reason
/// [`clock`] is asked for its ticks rather than the window handing them over:
/// the timing of an appearance check is this program's business.
fn next_system_check() -> Task<App> {
    Task::perform(
        async {
            std::thread::sleep(SYSTEM_POLL);
            os::system_prefers_dark()
        },
        App::SystemTheme,
    )
}

/// How long one step of a confirmation's wait lasts.
///
/// `countdown_seconds` decides how *many* steps a job gets; this decides how far
/// apart they are. The session counts in steps rather than in time, so the two
/// have to agree on what a step is worth, and one second is the only sensible
/// reading of a dialog that says "3 秒后可以开始".
const COUNTDOWN_STEP: Duration = Duration::from_millis(1_000);

/// Schedules the next step of a confirmation's wait.
///
/// A one-shot that re-arms from [`Boot::update`], like [`next_system_check`]:
/// the clock here decides when, the session decides how long is left, and
/// neither needs to know the other's business.
///
/// It blocks the worker with `std::thread::sleep`, and that is worth being
/// careful about rather than copying around: every task in one `update` is
/// polled on one thread, so a sleep here also holds up whatever else the same
/// message produced. A second is by far the longest wait in the program, and
/// the reason it is tolerable is that nothing on the critical path shares its
/// batch — the frame clock used to, and a dialog's entrance animation was a
/// second late because of it. See [`clock`] before adding another timed task
/// here, or before assuming a subscription and a task are interchangeable.
fn next_countdown_step() -> Task<App> {
    Task::perform(
        async {
            std::thread::sleep(COUNTDOWN_STEP);
        },
        |()| App::Countdown,
    )
}

/// How long one step of a 灵动通知's wait lasts.
///
/// A quarter of a second, which is finer than the design's ten-second fold
/// needs and still cheap: the wait is drawn as nothing, so the only thing the
/// resolution buys is that the fold happens when the sentence said it would
/// rather than up to a second later. It is deliberately *not* the frame clock —
/// that one is a subscription which exists exactly as long as an animation does,
/// and a notice can sit still for ten seconds in the middle of one.
const NOTICE_STEP: Duration = Duration::from_millis(250);

/// Schedules the next step of a 灵动通知's wait.
///
/// A one-shot that re-arms from [`Boot::update`], like [`next_countdown_step`]
/// and for the same reasons — including the one about `thread::sleep` blocking
/// whatever else shares its batch. Nothing on the critical path shares this one:
/// it is armed only while a notice is unfolded and counting, and the messages it
/// produces carry no effects.
fn next_notice_step() -> Task<App> {
    Task::perform(
        async {
            std::thread::sleep(NOTICE_STEP);
        },
        |()| App::NoticeTick,
    )
}

/// How often the window asks whether the machine has grown a drive.
///
/// There is no clock to hang this on, unlike the theme poll: the notification is
/// a broadcast (`WM_DEVICECHANGE`) rather than a value, so the work is done by
/// the window procedure hook in `panda_core::chrome` and all this does is look
/// at the flag it raises. A quarter of a second is the resolution of "the moment
/// you plug it in", and an idle check is one relaxed atomic swap with nothing
/// else in it — see [`device_watch`] for why that matters.
const DEVICE_POLL: Duration = Duration::from_millis(250);

/// The device-change watcher, as a subscription rather than a task.
///
/// It has to run for the whole life of the window: a drive can be plugged in at
/// any moment, and nothing in the state says when to start looking. So it is a
/// loop of its own rather than a one-shot that re-arms itself.
///
/// What it must **not** do is produce a message four times a second. A message
/// always repaints, and an idle window waking twenty-five times a second to
/// paint identical frames is precisely what the theme poll had to be argued out
/// of — it is tolerable there only because it stops the moment the appearance is
/// pinned. This one never stops, so the stream yields *only* when the flag has
/// actually been raised. The cost of an idle pass is one relaxed atomic swap and
/// a sleep.
fn device_watch() -> Subscription<App> {
    Subscription::run(|| {
        iced::stream::channel(1, |mut output| async move {
            use iced::futures::SinkExt;

            loop {
                std::thread::sleep(DEVICE_POLL);

                if !chrome::device_change_seen() {
                    continue;
                }

                if output.send(()).await.is_err() {
                    break;
                }
            }
        })
    })
    .map(|()| App::DevicesChanged)
}

/// Where the 灵动通知 on screen is in its life.
///
/// The session owns what a notice *says* and which switch governs it. Where it
/// is on screen, and how much of its wait is left, belong here, because both are
/// clocks — and a clock is a thing a window has and the session deliberately
/// does not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NoticePhase {
    /// Nothing on screen.
    Idle,
    /// The pill, unfolded over the top of the content column, counting down.
    Unfolded,
    /// The box, folded into the head of the rail. It stays until it is
    /// dismissed: it is an offer, and the whole point of folding it rather than
    /// closing it is that it does not expire.
    Folded,
}

/// The 灵动通知, in flight.
#[derive(Debug)]
struct Notice {
    /// What is on screen.
    ///
    /// A copy rather than a live read of `session.toast`: the session's copy is
    /// replaced and cleared from a dozen places, and a window that followed it
    /// frame by frame would have the pill vanish in the middle of its own
    /// animation. The two are reconciled once per message by
    /// [`Boot::sync_notice`].
    toast: Option<Toast>,
    phase: NoticePhase,
    /// Seconds left before it folds or closes. Only meaningful while unfolded.
    remaining: f32,
    /// The entrance: 0 is a pill that has just appeared, 1 is one that is simply
    /// there.
    arrive: Ease,
    /// How far the fold has gone — 0 is the pill over the workspace, 1 is the
    /// box in the head of the rail.
    ///
    /// One value drives four things, and that is the point of it: the pill's
    /// shrink and fade, the box's growth out of nothing, the navigation rows
    /// sliding down to make room for it, and — in reverse — the box's own
    /// departure when the offer is taken up. Animated separately they would
    /// arrive at four different times and the gesture would read as four.
    fold: Ease,
}

impl Notice {
    fn idle() -> Self {
        Self {
            toast: None,
            phase: NoticePhase::Idle,
            remaining: 0.0,
            arrive: Ease::shown(),
            fold: Ease::amount(0.0),
        }
    }
}

/// How long a notice waits before it folds or closes, in seconds.
///
/// Zero means "not at all", which is how `不自动收起` reads from the waiting
/// loop's side: a wait of zero is a wait that is already over, so no clock is
/// armed and the notice simply sits where it is until it is dismissed by hand.
fn fold_wait(timeout: NoticeTimeout) -> f32 {
    timeout.seconds().unwrap_or(0.0)
}

/// A glyph for each kind of notice, for the folded form where there is no room
/// for a sentence.
///
/// Shape before wording: the box at the head of the rail is read at a glance,
/// and the four offers are told apart by which part of the product they are
/// about rather than by the two words next to the glyph.
///
/// Shared with the settings page, which lists the same kinds in the same order:
/// a category that is drawn as a USB plug on the rail must not be drawn as
/// anything else in the row that switches it off.
pub(crate) fn notice_glyph(kind: ToastKind) -> Glyph {
    match kind {
        ToastKind::Device => Glyph::UsbDown,
        ToastKind::Kernel => Glyph::Update,
        ToastKind::Ventoy => Glyph::Disc,
        ToastKind::Maker => Glyph::Install,
        ToastKind::Signature => Glyph::Shield,
        ToastKind::General => Glyph::Bell,
    }
}

pub struct Boot {
    session: Session,
    id: Option<window::Id>,
    /// The sidebar width, in flight.
    rail: Ease,
    /// How much of the page is visible, in flight. `1.0` when settled.
    fade: Ease,
    /// How much of the dialog layer is visible, in flight. `1.0` when settled,
    /// and whenever no dialog is up.
    ///
    /// Drives the scrim alpha and border emphasis only; dialog contents are
    /// painted from the steady palette from frame one so text and icon caches
    /// stay warm.
    dialog_fade: Ease,
    /// Whether a dialog was up on the previous message, so one being raised can
    /// be noticed.
    ///
    /// The dialog's *contents* are deliberately not compared. A dialog that
    /// changes what it says — the confirm panel re-reading whether the output
    /// file is already there, say — is still the same dialog, and replaying its
    /// entrance every time a message arrives would make it flicker.
    dialog_open: bool,
    /// Which settings tab is open. Not persisted: see [`App::SettingsGroup`].
    settings_group: SettingsGroup,
    /// Which About tab is open. Not persisted, for the same reason.
    about_tab: pages::AboutTab,
    /// The view the fade currently belongs to, so a change can be noticed.
    view: ViewKey,
    /// The previous frame's timestamp, for the step above.
    frame: Option<Instant>,
    /// Whether the clock was running on the previous message.
    ///
    /// Used for one thing: noticing that it has just started, which is when
    /// `frame` has to be forgotten. See [`Boot::update`].
    clock_running: bool,
    /// The pages walked through this session, oldest first; the last entry is
    /// what the header's back button returns to.
    ///
    /// It is a path rather than a log — see [`Boot::remember`] — and it belongs
    /// to the window rather than to the product, so it is neither saved nor
    /// part of the session.
    history: Vec<Section>,
    /// What the native window chrome ended up as.
    ///
    /// `None` until it has been arranged. Removing the maximise box needs the
    /// window to exist, and the earliest the handle can be used is the message
    /// that carries it — but if the window is not on screen yet the attempt is
    /// repeated on the next frame, which is why this is an `Option` rather than
    /// a flag.
    chrome: Option<chrome::Applied>,
    /// Frames spent trying, so a window that never appears cannot keep the
    /// clock running forever.
    chrome_tries: u8,
    /// How much of the *new* palette is on screen, in flight. `1.0` when
    /// settled, which is the state it is in for all but a third of a second
    /// after an appearance change.
    theme: Ease,
    /// The palette the crossfade is leaving, captured at the moment the mode
    /// changed.
    ///
    /// Recomputing it from the current settings would not do: by the time the
    /// blend is asked for a colour the settings already hold the *new* mode, so
    /// there would be nothing left to blend from.
    theme_from: Skin,
    /// The appearance actually being painted — [`ThemeMode::Auto`] after it has
    /// been answered against the desktop. Held rather than recomputed so a
    /// change can be *noticed*, which is what starts the crossfade.
    rendered: ThemeMode,
    /// What the desktop last said about its own appearance.
    system_dark: bool,
    /// Whether a system-theme poll is in flight. The poll is a one-shot task
    /// that re-arms itself, and this keeps it from being double-armed by a
    /// message that arrives while one is already waiting.
    watching: bool,
    /// Whether a countdown step is in flight, for the same reason.
    counting: bool,
    /// The 灵动通知, in flight.
    notice: Notice,
    /// Whether a notice step is in flight, for the same reason as `counting`.
    notice_waiting: bool,
    /// Which numeric read-out has been opened for typing, if any.
    ///
    /// A view of the page rather than a fact about the product, exactly like
    /// `settings_group` beside it: nothing about a half-typed number belongs in
    /// the session or in the saved preferences.
    editing: Option<pages::NumberEdit>,
    /// What has been typed into it.
    ///
    /// Kept beside `editing` rather than inside the session because the two
    /// exist and die together: a buffer with no open read-out is a number
    /// nobody is looking at, and an open read-out with no buffer would have to
    /// be re-seeded from the preference on every keystroke — which is exactly
    /// what the field is *not* showing.
    typed: String,
    /// Which of the 自定义 switches are on, in the order the page draws them.
    ///
    /// A view of the page rather than a fact about the product — nothing here
    /// has been written to an image yet — so it lives beside `settings_group`
    /// instead of in the session. The defaults are the ones the PE ships with:
    /// the command line, the screen keyboard, the recycle bin and the hardware
    /// panel are on, the input method is on, and the "only on touch devices"
    /// rule is the one that decides the keyboard at boot.
    /// Which page of 自定义 is on screen, if any.
    custom: pages::CustomView,
    /// Whether the window has already offered to fetch a missing kernel.
    ///
    /// Asked once per run: the offer opens a dialog, and reopening it every
    /// time the user walks back into 自定义 would be nagging rather than
    /// helping.
    kernel_asked: bool,
    /// Set when the next view change already opens a modal dialog over the
    /// new page, so the page itself snaps in instead of crossfading underneath
    /// the arriving dialog's scrim.
    skip_page_fade_once: bool,
}

/// The window this screen can hold: the design size on a desktop, the screen
/// minus a margin on a laptop or a VM, and a floor that follows the screen down
/// instead of insisting on a height the display does not have.
fn initial_window() -> (Size, Size) {
    let (available_w, available_h) =
        chrome::work_area().unwrap_or((metrics::WINDOW_W, metrics::WINDOW_H));

    (
        Size::new(
            chrome::fit_to(metrics::WINDOW_W, metrics::WINDOW_MIN_W, available_w),
            chrome::fit_to(metrics::WINDOW_H, metrics::WINDOW_MIN_H, available_h),
        ),
        Size::new(
            metrics::WINDOW_MIN_W.min(available_w),
            metrics::WINDOW_MIN_H.min(available_h),
        ),
    )
}

pub fn run() -> iced::Result {
    let (size, min_size) = initial_window();
    iced::application(brand::PRODUCT_NAME, Boot::update, Boot::view)
        .subscription(Boot::subscription)
        .theme(Boot::theme)
        .settings(iced::Settings {
            // MiSans travels inside the executable instead of being looked up
            // on the machine. iced hands these bytes to its font database
            // before the first frame, so the interface is the same typeface on
            // Windows 7 and Windows 11 alike, and no text falls back to a
            // system face because the user happens not to have it installed.
            fonts: vec![Cow::Borrowed(theme::INTERFACE_FONT)],
            default_font: Font::with_name(theme::UI_FONT),
            default_text_size: 15.0.into(),
            ..iced::Settings::default()
        })
        .window(window::Settings {
            size,
            min_size: Some(min_size),
            position: window::Position::Centered,
            // The window is drawn by this program from its own 52px bar, and
            // that bar is the only place the product name and the two buttons
            // appear. Leaving the platform decoration on would put a second,
            // differently-proportioned title bar directly above it.
            //
            // Removing the caption is only half of it: Windows keeps
            // `WS_MAXIMIZEBOX` in the style regardless, which is what lets it
            // maximise a window that has one size. `chrome::adopt` takes that
            // away once the window exists — see the note there.
            decorations: false,
            ..window::Settings::default()
        })
        .run_with(Boot::start)
}

impl Boot {
    /// Builds the initial state and asks for the window handle. Named `start`
    /// rather than `new` because it also returns the first task to run, and
    /// `new` returning a tuple reads like a mistake.
    fn start() -> (Self, Task<App>) {
        let session = Session::new();
        let folded = session.prefs.sidebar_folded;

        // Read out before `session` is moved into the struct below. The initial
        // view is the section the session opens on, and the tab is the default
        // group, so `view` and `settings_group` agree from the first frame
        // rather than only after the first message.
        let section = session.section;
        let group = SettingsGroup::default();
        let about = pages::AboutTab::default();
        let animate = session.prefs.animate;
        // A dialog can already be up on the first frame — the session raises the
        // XP notice before the window exists — and one that was raised before
        // anything was drawn has nothing to fade in *from*.
        let dialog_open = session.dialog.is_some();

        // The appearance is resolved once, before the first frame, so the window
        // opens on the palette it will keep rather than crossfading into it on
        // startup. Asking the desktop costs one registry read.
        let system_dark = os::system_prefers_dark();
        let rendered = session.prefs.theme.resolve(system_dark);
        let skin = Skin::new(
            rendered,
            session.prefs.hue,
            session.prefs.corner_scale,
        );

        (
            Boot {
                session,
                id: None,
                // The rail starts settled at whatever the saved preference asks
                // for, so a restart does not animate a fold that already
                // happened last session. The page is the opposite: it is the
                // one thing that *should* arrive, which is what makes the
                // window feel like it opened — unless the user has turned
                // animations off, in which case it is simply already there.
                rail: Ease::pixels(rail_width(folded)),
                fade: if animate {
                    Ease::fade_in()
                } else {
                    Ease::shown()
                },
                // Settled from the start for the same reason as above: no dialog
                // is arriving, so there is nothing to fade.
                dialog_fade: Ease::shown(),
                dialog_open,
                settings_group: group,
                about_tab: about,
                view: ViewKey {
                    section,
                    screen: ScreenKind::Idle,
                    settings: group,
                    about,
                    custom: pages::CustomView::Closed,
                },
                frame: None,
                // Nothing has been updated yet, so the clock has not started.
                // The first `update` sees it start and clears `frame`, which is
                // already `None`; the two agree by accident rather than by
                // agreement, and this is the accident.
                clock_running: false,
                history: Vec::new(),
                chrome: None,
                chrome_tries: 0,
                theme: Ease::crossfaded(),
                theme_from: skin,
                rendered,
                system_dark,
                watching: false,
                counting: false,
                notice: Notice::idle(),
                notice_waiting: false,
                editing: None,
                // A read-out is never open on the first frame, so this is the
                // empty string and not a seeded number.
                typed: String::new(),
                custom: pages::CustomView::Closed,
                kernel_asked: false,
                skip_page_fade_once: false,
            },
            window::get_oldest().map(App::Window),
        )
    }

    pub fn skin(&self) -> Skin {
        let target = Skin::new(
            self.rendered,
            self.session.prefs.hue,
            self.session.prefs.corner_scale,
        );

        // While the crossfade is in flight the interface is painted from a
        // palette that exists in neither mode. That is the transition: iced has
        // no opacity to animate, so the only way to show one palette becoming
        // another is to hand every colour a value between the two until the
        // blend is done — at which point this returns `target` untouched.
        if self.theme.running() {
            Skin::blend(&self.theme_from, &target, self.theme.current)
        } else {
            target
        }
    }

    /// Starts the crossfade if the appearance being painted is out of date.
    ///
    /// Called after every message rather than from `SetTheme` alone, so the
    /// transition also runs when the *desktop* changes underneath a window set
    /// to follow it — which is the case the option exists for, and the one no
    /// single message can be hooked to.
    fn sync_theme(&mut self) {
        let wanted = self.session.prefs.theme.resolve(self.system_dark);
        if wanted == self.rendered {
            return;
        }

        // Read what is on screen *before* `rendered` moves, so the blend has a
        // starting palette rather than two copies of the destination.
        self.theme_from = self.skin();
        self.rendered = wanted;

        if self.session.prefs.animate {
            self.theme.restart();
        } else {
            self.theme.current = self.theme.target;
        }
    }

    /// Keeps a desktop-appearance poll in flight while the theme follows the
    /// system, and lets it lapse when it does not.
    ///
    /// Returning `Task::none` in the second case is the point: a window set to a
    /// fixed appearance should not be waking a thread every second to ask a
    /// question whose answer it has decided to ignore.
    fn watch_system(&mut self) -> Task<App> {
        if self.session.prefs.theme != ThemeMode::Auto {
            self.watching = false;
            return Task::none();
        }

        if self.watching {
            return Task::none();
        }

        self.watching = true;
        next_system_check()
    }

    fn theme(&self) -> Theme {
        self.skin().iced_theme()
    }

    /// What the window is listening to: the frame clock while anything is
    /// moving, and the device-change flag for as long as the window exists.
    ///
    /// The two are batched rather than chosen between. The clock is the 60Hz
    /// thread and stops the moment nothing is moving; the device watch is a
    /// quarter-second loop that says nothing until there is something to say.
    fn subscription(&self) -> Subscription<App> {
        let clock = if self.animating() {
            clock()
        } else {
            Subscription::none()
        };

        Subscription::batch([clock, device_watch()])
    }

    /// Whether a confirmation is still waiting out its countdown.
    fn counting_down(&self) -> bool {
        matches!(
            &self.session.dialog,
            Some(Dialog::Confirm(confirm)) if confirm.is_waiting()
        )
    }

    /// Keeps the wait in front of a confirmation moving.
    ///
    /// The session owns the number and lowers it one step per
    /// [`Core::CountdownTick`]; the timer that produces those ticks lives here,
    /// because a clock is a thing a window has and the session deliberately does
    /// not. Without this the two halves never met: the dialog opened on
    /// "3 秒后可以开始" and stayed there for as long as it was left open, with the
    /// button disabled, so every job that needs confirming — making a drive,
    /// building an image, restoring, rebooting — could not be started at all.
    ///
    /// Armed from `update` rather than from the message that opens the dialog,
    /// so it covers every dialog with a wait and stops without a special case
    /// the moment the last step lands or the user cancels.
    fn watch_countdown(&mut self) -> Task<App> {
        if !self.counting_down() {
            self.counting = false;
            return Task::none();
        }

        if self.counting {
            return Task::none();
        }

        self.counting = true;
        next_countdown_step()
    }

    // --- the 灵动通知 --------------------------------------------------------

    /// Brings the window's copy of the notice in line with the session's.
    ///
    /// Called after every message rather than at each of the dozen places that
    /// can raise, replace, switch off or dismiss a notice — the same arrangement
    /// the page fade and the dialog entrance use, and for the same reason: "what
    /// is on screen now" is one question with one answer.
    ///
    /// A notice that is *already* showing and unchanged is left alone, which is
    /// what keeps the wait from restarting every time an unrelated message
    /// arrives.
    fn sync_notice(&mut self) {
        let wanted = self.session.toast.clone();
        let same = wanted == self.notice.toast;

        // An unchanged notice that is *still up* is left alone, which is what
        // keeps the wait from restarting every time an unrelated message
        // arrives.
        //
        // `phase` is part of the condition because the window holds on to a
        // dismissed notice's copy for as long as its fold takes to run back to
        // nothing — the box at the head of the rail has to have something to
        // shrink out of. A notice raised again inside that window is a new
        // notice even when it says exactly what the last one said.
        if same && self.notice.phase != NoticePhase::Idle {
            return;
        }

        let Some(toast) = wanted else {
            // Dismissed, answered, or switched off, from either side.
            self.notice.phase = NoticePhase::Idle;

            // The fold has to be *sent back*, not merely left where it was. The
            // box at the head of the rail is drawn from the fold, so a notice
            // switched off while its box was still growing — which is exactly
            // what happens the first time somebody tries the switch that
            // governs it — would otherwise leave the box standing there with
            // nothing behind it to explain why.
            self.notice.fold.target = 0.0;
            return;
        };

        // A new notice — possibly replacing one that was still unfolded, and
        // possibly replacing one that had already folded away — so it arrives
        // from the beginning and in the unfolded form.
        self.notice.remaining = fold_wait(self.session.prefs.notice_timeout);
        self.notice.phase = NoticePhase::Unfolded;
        self.notice.fold.current = 0.0;
        self.notice.fold.target = 0.0;
        self.notice.arrive.restart();
        self.notice.toast = Some(toast);
    }

    /// Lets go of a notice the window has finished putting away.
    ///
    /// [`Boot::sync_notice`] keeps a dismissed notice's copy until its fold has
    /// run all the way out, because the box it is leaving has to have something
    /// to draw on the way — a glyph and a few characters that fade with it. This
    /// is where the copy is finally dropped, and it is a frame after `fold`
    /// reaches zero rather than a message before: the frame that draws `fold`
    /// at zero is the frame the box has no height, so the copy is never needed
    /// again.
    fn settle_notice(&mut self) {
        if self.notice.phase == NoticePhase::Idle
            && self.notice.fold.current <= 0.0
            && !self.notice.fold.running()
        {
            self.notice.toast = None;
        }
    }

    /// Keeps a notice's wait moving, while there is a wait to keep.
    ///
    /// Stops of its own accord in three cases and needs no special case for any
    /// of them: nothing on screen is showing; the notice has folded, which is
    /// where an offer stops being timed; or the user asked for no wait at all.
    fn watch_notice(&mut self) -> Task<App> {
        // The wait is a whole number of steps by design — five seconds is twenty
        // of them — but the countdown is read as a range rather than as a value
        // anyway, and [`Boot::notice_tick`] pins the step that overshoots back to
        // exactly zero. Subtracting a quarter second forty times is not the place
        // to assume an `f32` lands on its endpoint.
        let counting = self.notice.phase == NoticePhase::Unfolded && self.notice.remaining > 0.0;

        if !counting {
            self.notice_waiting = false;
            return Task::none();
        }

        if self.notice_waiting {
            return Task::none();
        }

        self.notice_waiting = true;
        next_notice_step()
    }

    /// A step of a notice's wait has landed.
    fn notice_tick(&mut self) {
        self.notice_waiting = false;

        if self.notice.phase != NoticePhase::Unfolded {
            return;
        }

        self.notice.remaining -= NOTICE_STEP.as_secs_f32();
        if self.notice.remaining > 0.0 {
            return;
        }

        self.notice.remaining = 0.0;

        // What happens now is the notice's own kind's business. An offer folds
        // into a box at the head of the rail and stays there, because the whole
        // point of folding rather than closing is that an offer does not expire;
        // a report has said everything it has to say and goes.
        //
        // Retiring a folded offer is the *session's* to do, and it does it on
        // the way into the page it points at — see the `Navigate` arm of
        // `Session::update`. Nothing here can: the box is not a control of the
        // notice's, and an offer that had to be clicked off by hand would be a
        // second thing to dismiss.
        let folds = self
            .notice
            .toast
            .as_ref()
            .is_some_and(|toast| toast.kind.docks());

        if folds {
            self.notice.phase = NoticePhase::Folded;
            self.notice.fold.target = 1.0;
        } else {
            self.dismiss_notice();
        }
    }

    /// Takes the notice off the screen, session and all.
    ///
    /// The session's copy is the one that matters — it is what [`Boot::sync_notice`]
    /// reads — so this goes through the same message a click on the pill has
    /// always sent rather than clearing the window's copy behind its back.
    ///
    /// `DismissToast` is a state change with no effects, so there is nothing for
    /// the front end to carry out and the task `apply` hands back is empty. It
    /// is dropped anyway because neither caller — a timer landing, or a click —
    /// has anywhere to return it to.
    fn dismiss_notice(&mut self) {
        if self.session.toast.is_none() {
            return;
        }

        let effects = self.session.update(Core::DismissToast);
        self.apply(effects);
        self.sync_notice();
    }

    /// Whether anything is still in flight: the rail, the page fade, the
    /// dialog's entrance, the light/dark crossfade, or the start-up retry that
    /// arranges the native window chrome.
    ///
    /// While this is false no tick is scheduled at all, so an idle window is
    /// never repainted sixty times a second. Start-up is the exception,
    /// because the chrome can only be arranged once the window exists and until
    /// then the clock is what retries it.
    fn animating(&self) -> bool {
        self.rail.running()
            || self.fade.running()
            || self.dialog_fade.running()
            || self.theme.running()
            || self.notice.arrive.running()
            || self.notice.fold.running()
            || self.chrome.is_none()
    }

    /// Asks for the maximise box to go and the frame to be rounded, once.
    ///
    /// Attempted from the frame clock rather than from the message that carries
    /// the window handle, so a window that is not on screen yet is simply
    /// retried on the next frame. After [`CHROME_TRIES`] frames the attempt is
    /// recorded as finished regardless, so a machine where the lookup fails
    /// does not keep the clock alive.
    fn settle_chrome(&mut self) {
        /// Roughly one second of frames.
        const CHROME_TRIES: u8 = 60;

        if self.chrome.is_some() || self.chrome_tries >= CHROME_TRIES {
            return;
        }

        self.chrome_tries += 1;
        let applied = chrome::adopt();
        if applied.window_found || self.chrome_tries >= CHROME_TRIES {
            self.chrome = Some(applied);
        }
    }

    pub fn update(&mut self, message: App) -> Task<App> {
        let task = self.dispatch(message);

        // A message can change the rail's shape — the fold toggle, the settings
        // pane, the window's own size — so the target is re-read once, here,
        // rather than remembered at each of those call sites.
        self.rail.target = rail_width(self.session.prefs.sidebar_folded);

        // A page that has just come to the front fades in. This is checked
        // after every message rather than at each of the nine places that can
        // change pages, because "did the content change" is one question with
        // one answer, and the dispatch sites would each have to answer it.
        let view = self.view_key();
        if view != self.view {
            self.view = view;
            if self.skip_page_fade_once || self.session.dialog.is_some() {
                // A dialog is (or is about to be) on top of this page: leave
                // the page settled so only the scrim animates.
                self.fade.current = self.fade.target;
            } else {
                self.fade.restart();
            }
            self.skip_page_fade_once = false;

            // A page or tab change ends any half-typed number, and it is checked
            // here for the same reason the fade is: the row the field belonged
            // to is not on screen any more, and coming back to it should show
            // the read-out the user left, not a field still holding a "30" that
            // was never a number. Doing it here rather than in the three arms
            // that can change pages — `Core::Navigate`, `App::SettingsGroup`
            // and `App::AboutTab` — keeps the three from having to agree.
            self.editing = None;
            self.typed.clear();
        }

        // A dialog that has just been raised fades in, for the same reason a
        // page does and by the same means — and, like the page, it is checked
        // here rather than at each of the dozen places that raise one, because
        // "is a dialog up" is one question with one answer.
        //
        // Closing does not animate, and not only because the panel stops being
        // drawn the moment it is gone: the clock would then run for a fifth of a
        // second over a screen with nothing moving on it. Snapping the value
        // back to settled on the way out is what keeps that from happening.
        let dialog_open = self.session.dialog.is_some();
        if dialog_open != self.dialog_open {
            self.dialog_open = dialog_open;

            if dialog_open {
                self.dialog_fade.restart();
                // Never run a full-page colour fade underneath the dialog's
                // scrim fade: the scrim covers the whole window anyway.
                self.fade.current = self.fade.target;
            } else {
                self.dialog_fade.current = self.dialog_fade.target;
            }
        }

        // The appearance is re-resolved from the same place, and for the same
        // reason: three things can move it — the settings, the desktop, and the
        // preference file being reloaded — and only one of them has a message of
        // its own.
        self.sync_theme();

        // And the notice, from the same place again: any message can raise,
        // replace, switch off or dismiss one, and the window keeps its own copy
        // of what it is showing.
        self.sync_notice();

        if !self.session.prefs.animate {
            self.rail.current = self.rail.target;
            self.fade.current = self.fade.target;
            self.dialog_fade.current = self.dialog_fade.target;
            self.theme.current = self.theme.target;
            self.notice.arrive.current = self.notice.arrive.target;
            self.notice.fold.current = self.notice.fold.target;
            self.frame = None;
        }

        // A notice that has finished being put away lets go of its copy. It is
        // read after the snap above so that a window with animations off does
        // it in the same message it was dismissed in, and after the step inside
        // `App::Tick` for the reason the snap order gives.
        self.settle_notice();

        // The desktop poll re-arms itself while it is wanted, and stops when the
        // appearance is pinned to one mode.
        let watch = self.watch_system();

        // The same arrangement for the wait in front of a confirmation: armed
        // while the dialog is counting, gone the moment it is not.
        let countdown = self.watch_countdown();

        // And for a notice's wait, one step coarser: it serves the fold, which
        // is the only timed thing in the interface that outlives the clock.
        let notice = self.watch_notice();

        // The clock is a subscription now, so there is nothing to re-arm here —
        // but a clock that has *started* has to forget when it last ticked.
        //
        // `frame` holds the timestamp of the previous tick, and the step it
        // computes is the gap since. That gap is animation time only while the
        // clock is running: the first message after an idle minute would hand
        // `Ease::step` the whole minute, which `MAX_STEP` clamps to fifty
        // milliseconds — an eighth of the design's 0.18s, taken in a single
        // frame. The motion then reads as a snap followed by a short slide. It
        // is not a hypothetical: the page fade measured 0.8 of the way in at
        // 46ms, because 60% of it happened on the first frame.
        //
        // Noting that the clock was stopped, and clearing the timestamp when it
        // starts again, makes that first frame one frame long instead. Every
        // restart goes through here — the rail, the page fade, the dialog, the
        // crossfade — so no call site has to remember.
        let animating = self.animating();

        if animating && !self.clock_running {
            self.frame = None;
        }

        self.clock_running = animating;

        Task::batch([task, watch, countdown, notice])
    }

    /// Which view the content area is showing.
    fn view_key(&self) -> ViewKey {
        ViewKey {
            section: self.session.section,
            // Matched by reference: `Screen` carries the running job's state
            // and is not `Copy`, so a match on the value would be a move out of
            // the session.
            screen: match &self.session.screen {
                Screen::Idle => ScreenKind::Idle,
                Screen::Running(_) => ScreenKind::Running,
                Screen::Done(_) => ScreenKind::Done,
                Screen::Failed(_) => ScreenKind::Failed,
            },
            settings: self.settings_group,
            about: self.about_tab,
            custom: self.custom,
        }
    }

    fn dispatch(&mut self, message: App) -> Task<App> {
        match message {
            App::CustomGo(view) => {
                self.custom = view;

                // 自定义 cannot do anything without a kernel, so the first time
                // the page is opened without one the window asks instead of
                // waiting to be asked. `Begin` is what puts the dialog up — see
                // `Session::kernel_confirm`.
                if view != pages::CustomView::Closed
                    && !self.kernel_asked
                    && kernel::probe().is_none()
                {
                    self.kernel_asked = true;
                    self.skip_page_fade_once = true;
                    return Task::done(App::Session(Core::Begin(JobKind::FetchKernel)));
                }

                Task::none()
            }

            App::CustomToggle(which) => {
                match which {
                    pages::CustomSwitch::Ps => self.session.custom.ps = !self.session.custom.ps,
                    pages::CustomSwitch::Hrime => {
                        let custom = &mut self.session.custom;
                        custom.scheme = if custom.scheme == custom::Scheme::Off {
                            custom::Scheme::Mixed
                        } else {
                            custom::Scheme::Off
                        };
                    }
                    pages::CustomSwitch::Recycle => {
                        self.session.custom.recycle = !self.session.custom.recycle
                    }
                    pages::CustomSwitch::Hardware => {
                        self.session.custom.hardware = !self.session.custom.hardware
                    }
                    pages::CustomSwitch::Keyboard => {
                        self.session.custom.keyboard = !self.session.custom.keyboard
                    }
                    pages::CustomSwitch::Net => {
                        self.session.custom.menu.network = !self.session.custom.menu.network
                    }
                    pages::CustomSwitch::MapDrive => {
                        self.session.custom.menu.map_drive = !self.session.custom.menu.map_drive
                    }
                    pages::CustomSwitch::Folder => {
                        self.session.custom.menu.custom_folder =
                            !self.session.custom.menu.custom_folder
                    }
                    pages::CustomSwitch::Badge => {
                        self.session.custom.menu.badge = !self.session.custom.menu.badge
                    }
                }
                Task::none()
            }

            App::CustomScheme(scheme) => {
                self.session.custom.scheme = scheme;
                Task::none()
            }

            App::CustomShade(shade) => {
                self.session.custom.shade = shade;
                Task::none()
            }

            App::CustomHue(hue) => {
                self.session.custom.hue = hue;
                Task::none()
            }

            App::CustomExplorer(style) => {
                self.session.custom.explorer = style;
                Task::none()
            }

            App::CustomTaskbar(field) => {
                let taskbar = &mut self.session.custom.taskbar;
                match field {
                    pages::TaskbarField::Centered => taskbar.centered = !taskbar.centered,
                    pages::TaskbarField::Tray => taskbar.tray = !taskbar.tray,
                    pages::TaskbarField::Locked => taskbar.locked = !taskbar.locked,
                }
                Task::none()
            }

            App::CustomTool(index) => {
                if let Some(flag) = self.session.custom.tools.get_mut(index) {
                    *flag = !*flag;
                }
                Task::none()
            }

            App::CustomHive(index, hive) => {
                if let Some(slot) = self.session.custom.registry.get_mut(index) {
                    slot.hive = hive;
                }
                Task::none()
            }

            App::CustomDriver(index) => {
                if let Some(flag) = self.session.custom.drivers.get_mut(index) {
                    *flag = !*flag;
                }
                Task::none()
            }

            App::CustomBoot(field) => {
                let boot = &mut self.session.custom.boot;
                match field {
                    pages::BootField::FixLetters => boot.fix_letters = !boot.fix_letters,
                    pages::BootField::Hotkey => boot.hotkey_hardware = !boot.hotkey_hardware,
                    pages::BootField::Pin => boot.pin_tools = !boot.pin_tools,
                    pages::BootField::Tasks => boot.tasks = !boot.tasks,
                    pages::BootField::Text => boot.boot_text = !boot.boot_text,
                }
                Task::none()
            }

            App::CustomSave => {
                if let Some(reason) =
                    custom::blocker(&custom::Write::bundled(panda_core::kernel::write_path()))
                {
                    self.toast(reason.def.title.to_string(), true);
                    Task::none()
                } else {
                    Task::done(App::Session(Core::Customize))
                }
            }

            App::CustomReset => {
                self.session.custom = custom::Custom::default();
                self.toast("已还原成出厂设置", false);
                Task::none()
            }

            App::Window(id) => {
                self.id = id;
                self.settle_chrome();
                Task::none()
            }

            App::Tick(at) => {
                // See [`MAX_STEP`]: a tick that arrives late must not be handed
                // the whole gap, or the animation finishes in a single visible
                // step and reads as an instant jump.
                let elapsed = self
                    .frame
                    .map_or(TICK.as_secs_f32(), |last| {
                        last.elapsed().as_secs_f32()
                    })
                    .min(MAX_STEP);

                self.frame = Some(at);
                self.rail.step(elapsed);
                self.fade.step(elapsed);
                self.dialog_fade.step(elapsed);
                self.theme.step(elapsed);
                // The notice's two amounts travel on this clock as well, and
                // they are the ones easy to leave out, because a notice does
                // not *look* like an animation until the missing step shows:
                // the entrance is a `faded()` blend and the fold is a width,
                // and both of them rest at a value that renders as nothing at
                // all. Unstepped, `arrive` sits at the zero `sync_notice` sets
                // it to and the pill is painted entirely in the page's own
                // colour — legible only where its card covers something, plus
                // its close glyph. [`Boot::animating`] already asks for these
                // frames; the clock was running with nobody listening.
                self.notice.arrive.step(elapsed);
                self.notice.fold.step(elapsed);
                self.settle_chrome();
                Task::none()
            }

            App::SystemTheme(dark) => {
                // The poll has landed, so the next one is armed from `update`.
                self.watching = false;
                self.system_dark = dark;
                Task::none()
            }

            App::Countdown => {
                // The step has landed, so the next one is armed from `update`.
                // Whoever wanted the countdown may have closed the dialog in the
                // meantime, in which case `watch_countdown` simply arms nothing
                // and the wait stops where it was.
                self.counting = false;
                let effects = self.session.update(Core::CountdownTick);
                self.apply(effects)
            }

            App::NoticeTick => {
                self.notice_tick();
                Task::none()
            }

            App::DevicesChanged => {
                // The window procedure only raised a flag; deciding what to do
                // about it is the session's, and the answer is to look at the
                // drives again — which is also what says something if a drive
                // has just arrived or one the filter hides is sitting there.
                let effects = self.session.update(Core::RefreshDevices);
                self.apply(effects)
            }

            App::SettingsGroup(group) => {
                self.settings_group = group;
                Task::none()
            }

            App::AboutTab(tab) => {
                self.about_tab = tab;
                Task::none()
            }

            App::Drag => match self.id {
                Some(id) => {
                    let task: Task<App> = window::drag(id);
                    task
                }
                None => Task::none(),
            },

            App::OpenUpdate => {
                let effects = self.session.open_update();
                self.apply(effects)
            }

            App::BrowseIso => {
                // The save dialog is modal and runs on this thread. Nothing else
                // can be drawn while it is up, so there is nothing to overlap
                // with and no reason to move it off the update path.
                let suggested = self.session.prefs.iso_output.clone();
                let picked =
                    dialog::save_file("选择输出位置", "ISO 映像", "*.iso", &suggested);
                self.update(App::IsoOutput(picked))
            }

            App::IsoOutput(path) => match path {
                Some(path) => {
                    let effects = self
                        .session
                        .update(Core::SetIsoOutput(path.to_string_lossy().into_owned()));
                    self.apply(effects)
                }
                // Cancelling must not clear a path the user typed by hand.
                None => Task::none(),
            },

            App::Session(message) => {
                // Read before the session moves: the page being left is what the
                // header should offer to return to.
                if let Core::Navigate(to) = &message {
                    self.remember(*to);
                    // A rail click is a request to leave wherever the user was,
                    // 自定义 included — without this the page swallowed the
                    // click and the rail looked broken.
                    self.custom = pages::CustomView::Closed;
                }

                // An open read-out closes when anything else reaches the
                // session, and this is the cheap place to say so: every control
                // on the page — the slider beside the field, a switch, a tab, a
                // button — answers a click with a core message, so "the world
                // moved" and "the typed text is now stale" are the same event.
                // The one core message the read-out sends itself is the commit,
                // and that arm has already cleared both fields by the time it
                // gets here.
                //
                // Deliberately *not* wired to `App::Tick`: the clock runs on
                // every animated frame, and closing the field on a tick would
                // mean a field that could not be typed into at all.
                self.editing = None;
                self.typed.clear();

                let effects = self.session.update(message);
                self.apply(effects)
            }

            App::Back => match self.history.pop() {
                Some(previous) => {
                    // Straight into the session: the step was already recorded
                    // when the user walked it forwards, so running `remember`
                    // again here would push the page being left and turn the two
                    // into a ping-pong.
                    let effects = self.session.update(Core::Navigate(previous));
                    self.apply(effects)
                }
                None => Task::none(),
            },

            App::EditNumber(which) => {
                // Seeded from the value on screen, so the field opens holding
                // the number the user clicked rather than empty: they came to
                // change a digit, not to retype the whole thing.
                self.typed = match which {
                    pages::NumberEdit::EfiSize => self.session.prefs.efi_size_mib.to_string(),
                    pages::NumberEdit::Hue => format!("{:.0}", self.session.prefs.hue),
                };
                self.editing = Some(which);

                // The click that opens the field is also the one that puts the
                // caret in it, so opening it is one gesture rather than two.
                // The focus is a task rather than a field on the widget because
                // the field is only in the tree from the *next* frame: iced
                // applies the operation after the layout that follows this
                // message, which is exactly when there is something to focus.
                text_input::focus(which.id())
            }

            App::TypedNumber(text) => {
                self.typed = text;
                Task::none()
            }

            App::CommitNumber => {
                let typed = std::mem::take(&mut self.typed);
                let Some(which) = self.editing.take() else {
                    return Task::none();
                };

                // Parsed loosely on purpose: "3072 " and "3072" are the same
                // number to the person who typed it. Whitespace is trimmed and
                // nothing else is: a field is not the place to enforce a
                // grammar the slider does not have either.
                //
                // Anything that does not parse — an empty field, or letters, or
                // a lone minus sign — leaves the preference alone. The core
                // clamps what does get through, so a typed 8 becomes the 2048
                // floor rather than a partition the planner cannot build.
                let Ok(value) = typed.trim().parse::<f32>() else {
                    return Task::none();
                };

                let message = match which {
                    // `as u32` saturates rather than wrapping, so a typed
                    // 4000000 arrives as `u32::MAX` and is clamped to the 8192
                    // ceiling by the session, exactly like the slider's own
                    // values are.
                    pages::NumberEdit::EfiSize => Core::SetEfiSize(value.round().max(0.0) as u32),
                    pages::NumberEdit::Hue => Core::SetHue(value),
                };

                let effects = self.session.update(message);
                self.apply(effects)
            }
        }
    }

    /// Whether the page header should offer a way back.
    ///
    /// Home never does. The window opens there, so "back" would have nowhere to
    /// go, and arriving at home from another page is a destination rather than
    /// a step.
    fn can_go_back(&self) -> bool {
        self.session.section != Section::Home && !self.history.is_empty()
    }

    /// Records the page being left, so the header can offer a way back to it.
    ///
    /// Going *back* must not push the page being left behind it: `A → B → A`
    /// would otherwise leave `[A, B]` on the stack, and the header would offer
    /// to return to B — the page the user has just come from. Truncating at the
    /// destination instead makes the history a path rather than a log of every
    /// click.
    fn remember(&mut self, to: Section) {
        let from = self.session.section;

        if from == to {
            return;
        }

        if let Some(position) = self.history.iter().position(|page| *page == to) {
            self.history.truncate(position);
        }

        self.history.push(from);

        /// Deeper than any real walk through six pages; the cap only stops a
        /// stuck pointer from growing the vector without bound.
        const HISTORY_LIMIT: usize = 16;

        if self.history.len() > HISTORY_LIMIT {
            self.history.remove(0);
        }
    }

    /// Carries out everything the session asked for that is not a state change.
    fn apply(&mut self, effects: Vec<Effect>) -> Task<App> {
        let mut tasks: Vec<Task<App>> = Vec::new();

        for effect in effects {
            match effect {
                Effect::Run(job) => {
                    // The engine works from a snapshot: the worker thread must
                    // not read state the interface is still mutating.
                    let preferences = self.session.prefs.clone();
                    let state = self.session.state.clone();
                    let device = self.session.selected_device().cloned();
                    let custom = self.session.custom.clone();
                    tasks.push(
                        runner::run(job, preferences, state, device, custom).map(App::Session),
                    );
                }

                Effect::Simulate(mode) => {
                    self.simulate(mode);
                }

                Effect::Reveal(path) => {
                    if !process::reveal(&path) {
                        self.toast("无法打开该位置", true);
                    }
                }

                Effect::OpenUrl(url) => {
                    let _ = os::open_url(url);
                }

                Effect::Copy(contents) => {
                    let copied = os::set_clipboard(&contents);
                    self.toast(
                        if copied {
                            "错误码已复制到剪贴板"
                        } else {
                            "复制失败，请手动选择后复制"
                        },
                        !copied,
                    );
                }

                Effect::ExportLog => {
                    match panda_core::archive::export_log(
                        &self.session.store,
                        &self.session.prefs,
                        &self.session.state,
                    ) {
                        Ok(path) => {
                            let name = path
                                .file_name()
                                .map(|name| name.to_string_lossy().into_owned())
                                .unwrap_or_else(|| path.display().to_string());
                            self.toast(format!("日志已导出：{name}"), false);
                        }
                        Err(error) => {
                            self.toast(format!("导出日志失败：{error}"), true);
                        }
                    }
                }

                Effect::SavePreferences => {
                    let _ = self
                        .session
                        .store
                        .save_preferences(&self.session.prefs);
                }

                Effect::SaveState => {
                    let _ = self.session.store.save_state(&self.session.state);
                }

                Effect::Rescan => {
                    self.session.rescan();
                }

                Effect::QuerySignature => {
                    // The tool blocks — it starts a process and reads its
                    // output — so it runs on iced's worker pool rather than
                    // here, and the session hears about it as a message like
                    // any other.
                    tasks.push(Task::perform(query_signature(), |report| {
                        App::Session(Core::SignatureReported(Box::new(report)))
                    }));
                }

                Effect::Taskbar(state) => {
                    // Both of these are direct calls rather than tasks: they go
                    // to the shell's own in-process object, take no time worth
                    // reporting, and the session has already decided what they
                    // should say. See `crate::notice`.
                    crate::notice::set_progress(state);
                }

                Effect::Notify(notice) => {
                    crate::notice::notify(&notice);
                }

                Effect::Minimize => {
                    if let Some(id) = self.id {
                        let task: Task<App> = window::minimize(id, true);
                        tasks.push(task);
                    }
                }

                Effect::Close => {
                    if let Some(id) = self.id {
                        let task: Task<App> = window::close(id);
                        tasks.push(task);
                    } else {
                        tasks.push(iced::exit());
                    }
                }
            }
        }

        Task::batch(tasks)
    }

    fn simulate(&mut self, mode: panda_core::qemu::BootMode) {
        let Some(device) = self.session.selected_device() else {
            self.toast("请先选择一个 U 盘", true);
            return;
        };

        let request = qemu::SimulationRequest::new(device.physical_disk, mode);

        match qemu::command(&request, &paths::qemu_executable()) {
            Ok(spec) => {
                let outcome = process::spawn_detached(&spec);
                if !outcome.started {
                    self.toast("无法启动模拟器", true);
                }
            }
            Err(problem) => {
                // Core already knows what this failure means and what the user
                // should do about it, so the toast quotes that rather than the
                // variant name.
                let failure = problem.failure();
                self.toast(
                    format!("{}（{}）", failure.def.title, failure.code()),
                    true,
                );
            }
        }
    }

    fn toast(&mut self, text: impl Into<String>, is_error: bool) {
        // Raised through the session's own filter rather than by writing the
        // field, so a message from this side is silenced by the same switches as
        // one from Core.
        self.session.raise(ToastKind::General, text, is_error, None);
    }

    // --- painting -----------------------------------------------------------

    pub fn view(&self) -> Element<'_, App> {
        let skin = self.skin();

        let base: Element<'_, App> = container(
            Column::with_children(vec![self.title_bar(skin), self.workspace(skin)])
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .style(style::page(skin))
        .into();
        let mut stack = Stack::new().push(base);

        if self.session.dialog.is_some() {
            stack = stack.push(self.overlay(skin));
        }

        // The 灵动通知's pill, while any of it is still over the workspace. The
        // folded end of the same gesture is not drawn here at all: it is the box
        // at the head of the rail, which `Boot::rail` puts in the layout and
        // grows out of nothing as this one shrinks into it. The two crossfade —
        // the pill's surface fades on `1 − fold²`, the box's on `fold²`, and
        // those two add up to one at every point of the gesture.
        //
        // Read from the window's copy rather than the session's so that every
        // number the notice is drawn from — the sentence, the kind, the arrival,
        // the fold — comes out of one struct. [`Boot::sync_notice`] is the only
        // place the two copies are allowed to differ, and it holds a dismissed
        // notice for exactly as long as this gesture is running the other way.
        let fold = self.notice.fold.current;
        if let Some(toast) = &self.notice.toast {
            if fold < 1.0 {
                stack = stack.push(island_pill(
                    toast,
                    skin,
                    self.notice.arrive.current,
                    fold,
                    self.rail.current,
                ));
            }
        }

        stack.into()
    }

    /// The 52px title bar: the rail's fold switch, the brand, and the two window
    /// buttons. Only minimise and close of those: the window is decorative
    /// elsewhere, and a maximise button on a fixed-size layout invites trouble.
    ///
    /// The fold switch is the one control here that is not about the window. It
    /// used to sit at the head of the rail, which is where a switch for the rail
    /// reads most naturally — but the head was also the only thing above the
    /// navigation, and a row that exists to hold one 24px button is 36 pixels
    /// taken off the top of a column that then has to fit six rows in the rest of
    /// it. Beside the brand it costs the rail nothing, and it is still the
    /// leftmost thing in the window.
    ///
    /// The brand mark is two-tone and its cut-outs are painted in the tile's own
    /// colour, so the tile underneath has to be the accent and the panda has to
    /// be drawn in the accent's foreground.
    fn title_bar(&self, skin: Skin) -> Element<'_, App> {
        let mark = container(icons::brand(
            metrics::LOGO_GLYPH,
            skin.on_primary(),
            skin.primary(),
        ))
        .width(Length::Fixed(metrics::LOGO_TILE))
        .height(Length::Fixed(metrics::LOGO_TILE))
        .center_x(Length::Fixed(metrics::LOGO_TILE))
        .center_y(Length::Fixed(metrics::LOGO_TILE))
        .style(style::brand_tile(skin));

        // No horizontal padding on the drag area of its own.
        //
        // `.titlebar{padding:0 10px 0 20px}` in the mock-up is the whole
        // offset, and the extra 12 the drag row used to carry put the mark at
        // 32 instead of 20 — adrift from the rail card below it, whose own left
        // edge is at 12.
        let drag = mouse_area(
            row![
                mark,
                text(brand::PRODUCT_NAME)
                    .size(15)
                    .font(skin.ui_font())
                    .color(skin.t90())
            ]
            .spacing(10.0)
            .align_y(Alignment::Center)
            .width(Length::Fill),
        )
        .on_press(App::Drag);

        // The switch is a sibling of the drag area rather than inside it, so that
        // the pointer coming down on the button folds the rail instead of moving
        // the window. Ten pixels to its right is the same gap the brand mark has
        // to the product name, which is what keeps the three of them reading as
        // one cluster.
        row![
            container(fold_button(self.session.prefs.sidebar_folded, skin)).padding(Padding {
                top: 0.0,
                right: 10.0,
                bottom: 0.0,
                left: 0.0,
            }),
            drag,
            chrome_button(Glyph::Minimize, App::Session(Core::Minimize), false, skin),
            chrome_button(Glyph::Close, App::Session(Core::Close), true, skin),
        ]
        .width(Length::Fill)
        .height(Length::Fixed(metrics::TITLEBAR_HEIGHT))
        .align_y(Alignment::Center)
        .padding(Padding {
            top: 0.0,
            right: 8.0,
            bottom: 0.0,
            left: 20.0,
        })
        .into()
    }

    fn workspace(&self, skin: Skin) -> Element<'_, App> {
        // The page fades in over the page background while the rail and the
        // title bar stay put: those two are the window, and only the content
        // is what changes when the user navigates. `faded` is a no-op once the
        // animation has settled, so this costs nothing at rest.
        let page = skin.faded(self.fade.current);

        // Whether a read-out is open for typing, and what is in it. Built once
        // here rather than at the two call sites below, which differ only in
        // whether the rail is on screen.
        let typing = self.editing.map(|which| pages::Typing {
            which,
            text: &self.typed,
        });

        // While a job runs, and while its result is on screen, the design takes
        // the navigation away entirely. Mid-write there is no "leave this task"
        // to offer — interrupting a format would leave the drive unusable — and
        // the completion and failure screens exist to be read and then acted on
        // with the buttons they carry, not navigated away from. So the content
        // column gets the whole window.
        if !matches!(self.session.screen, Screen::Idle) {
            // A job in flight takes the navigation away, so there is nothing to
            // go back to either — and leaving mid-write is not an offer the
            // running screen makes.
            return container(pages::workspace(
                &self.session,
                page,
                self.settings_group,
                self.about_tab,
                None,
                typing,
                self.custom,
            ))
            .padding(Padding {
                    top: 0.0,
                    right: metrics::BODY_PADDING,
                    bottom: metrics::BODY_PADDING,
                    left: metrics::BODY_PADDING,
                })
                .width(Length::Fill)
                .height(Length::Fill)
                .into();
        }

        let back = self.can_go_back().then_some(App::Back);

        row![
            self.rail(skin),
            pages::workspace(
                &self.session,
                page,
                self.settings_group,
                self.about_tab,
                back,
                typing,
                self.custom
            )
        ]
        .spacing(metrics::BODY_GAP)
        .padding(Padding {
            top: 0.0,
            right: metrics::BODY_PADDING,
            bottom: metrics::BODY_PADDING,
            left: metrics::BODY_PADDING,
        })
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    }

    // --- sidebar ------------------------------------------------------------

    fn rail(&self, skin: Skin) -> Element<'_, App> {
        let folded = self.session.prefs.sidebar_folded;

        // The animated value, not the target: this is the whole point of the
        // frame subscription.
        let width = self.rail.current;

        // How far a notice has folded into the head of the rail. Both the box
        // and the space it takes are read off it, so there is one number to be
        // wrong rather than three — see [`Boot::rail_cards`].
        let fold = self.notice.fold.current.clamp(0.0, 1.0);

        // Three cards rather than two, once something has folded into the head.
        //
        // The head is the notice's box, and the two questions about it are
        // answered separately on purpose. Whether it is drawn at all is the
        // window's copy of the notice — the same copy the pill is drawn from,
        // and it is held past dismissal for exactly as long as the fold takes to
        // run back, so the box has something to shrink out of (see
        // [`Boot::sync_notice`] and [`Boot::settle_notice`]). How tall it is and
        // how much colour it has is the fold alone, and nothing else — which is
        // what lets the same two lines of code serve the arrival and the
        // departure.
        //
        // It costs the navigation its place in the column while it is there,
        // and that is the shape the design asks for: a short box above the make
        // tools, a tall one for them, and the pinned pair at the foot. An empty
        // box held open for a notice that has not arrived is the one thing
        // deliberately *not* done — a permanent 52px hole at the top of the rail
        // is a lot of nothing on a window that is mostly rail.
        let mut cards: Vec<Element<'_, App>> = Vec::new();

        if fold > 0.0 {
            if let Some(toast) = &self.notice.toast {
                cards.push(Self::notice_box(toast, skin, folded, fold));
            }
        }

        // The make tools and the pinned pair are two cards rather than one
        // column with a hairline across it.
        //
        // The hairline was doing a job a line cannot do: the make tools are what
        // the window is *for*, and the pinned pair is the window's own chrome —
        // an offer about the app and two pages about the app. As one surface with
        // a 1px rule between the groups, the second group read as two more
        // entries in the list with something odd above them.
        //
        // The cards keep the single card's own inset, so every row lands exactly
        // where it did before: the separation is the window showing through in
        // between, and nothing else moves.
        let mut making: Vec<Element<'_, App>> = Vec::new();

        // The group heading is the wide rail's only.
        //
        // Both rails label their rows now, so the rule is not about whether the
        // names are there — it is about room for a heading *above* names. Wide,
        // the four rows are one line of text each and a heading is the only
        // thing grouping them; folded, they are two lines each and the card
        // nearly touches the head box, so a third line saying 「制作」 would cost
        // the pinned pair its place. It is also where the head's fold switch
        // used to be, before it moved into the title bar — see
        // [`Boot::title_bar`].
        if !folded {
            making.push(Self::rail_label(skin));
        }

        for section in Section::PRODUCTION {
            making.push(self.nav_item(section, skin, folded));
        }

        let mut pinned: Vec<Element<'_, App>> = Vec::new();

        let tip = self.session.update_tip();
        if tip.is_visible() {
            pinned.push(self.update_tab(tip, skin, folded));
        }

        // The page name used to stand in here when the folded rail drew icons
        // and nothing else — it was the only label left saying where the user
        // was. The folded rows carry their own names again, so the chosen row's
        // label *is* the answer and a second copy of it above the pinned pair
        // would be the rail saying the same thing twice.
        for section in Section::PINNED {
            pinned.push(self.nav_item(section, skin, folded));
        }

        // The rail's own inset, and the same 10/12 it has always had at each
        // width. It now sits on the cards instead of on the column around them,
        // which is what lets the gap between the two be the window's colour.
        let inset = Padding {
            top: 12.0,
            right: if folded { 10.0 } else { 12.0 },
            bottom: 12.0,
            left: if folded { 10.0 } else { 12.0 },
        };

        container(Self::rail_cards(cards, making, pinned, skin, inset, fold))
            .width(Length::Fixed(width))
            .height(Length::Fill)
            .into()
    }

    /// The rail's cards, stacked, with the head box's own share of the column.
    ///
    /// The column's spacing is 0 and every gap in it is a `Space` of a known
    /// height, which is what the notice's arrival needs: the box has to grow
    /// from no height *and* from no gap, or the making card would be 12 pixels
    /// lower from the first frame of the gesture while the box it is making
    /// room for is still nothing. `Column::spacing(BODY_GAP)` cannot animate,
    /// so the same 12 pixels are written twice here instead.
    ///
    /// The box's height and the box's gap are both on `fold²`, which is also
    /// what the box's own colours fade on. That is the whole of the arrival: at
    /// any point in the gesture the box occupies exactly as much of the column
    /// as it is visible, so it never reads as an empty frame waiting to be
    /// filled.
    fn rail_cards<'a>(
        head: Vec<Element<'a, App>>,
        making: Vec<Element<'a, App>>,
        pinned: Vec<Element<'a, App>>,
        skin: Skin,
        inset: Padding,
        fold: f32,
    ) -> Element<'a, App> {
        let risen = box_rise(fold);
        // Height and inset arrive together, already in step. Asking for them
        // separately is what the first version of this did, and it is how the
        // box came to be taller than its own padding for two thirds of the
        // gesture — see [`motion::head_box`].
        let head_size = head_box(fold);
        let mut column: Vec<Element<'a, App>> = Vec::new();

        if !head.is_empty() {
            // The box's own vertical inset, not the rail card's: its height is
            // the number the pill's last frame is matched against, and that
            // number has to be the box's outer height for the two to agree. The
            // horizontal inset is the card's, so the box's row lines up with the
            // navigation rows under it.
            //
            // The *vertical* inset scales with the box, and that is load-bearing
            // rather than decorative. Held at 10px, the box would spend the first
            // two thirds of the gesture with less room inside it than its own
            // padding — at half height it would have 7px of room for a 30px tile
            // — so the tile could not be drawn until the very last frame and the
            // arrival would be a pop. Scaled, the room inside is exactly the
            // row times how far the gesture has come, which is what
            // [`motion::box_fill`] reads and what gives the fade its room to
            // happen.
            let head_inset = Padding {
                top: head_size.inset,
                bottom: head_size.inset,
                ..inset
            };

            column.push(
                container(Column::with_children(head).spacing(2.0))
                    .width(Length::Fill)
                    .height(Length::Fixed(head_size.height))
                    .align_y(Alignment::Center)
                    .padding(head_inset)
                    .style(style::rail(skin.faded(risen)))
                    .into(),
            );
            column.push(Space::new(Length::Fill, Length::Fixed(risen * metrics::BODY_GAP)).into());
        }

        column.push(Self::rail_card(making, skin, inset));

        // The pinned group hangs off the foot of the rail rather than following
        // the make tools. The two were separated by this much space inside the
        // single card already; all that changed is that the space is now the
        // window's own colour.
        column.push(Space::new(Length::Fill, Length::Fill).into());
        column.push(Self::rail_card(pinned, skin, inset));

        Column::with_children(column).into()
    }

    /// The box a folded notice lands in, at the head of the rail.
    ///
    /// Its row is [`metrics::ISLAND_BOX_ROW`] tall — the same 32 the update tab
    /// uses — so that the box plus its own inset comes to within a couple of
    /// pixels of the pill that lands on it. That is the point of the number: the
    /// pill's last frame and the box's first are meant to be the same rectangle,
    /// and the hand-over between them is meant to be a fade rather than a jump.
    ///
    /// Folded, the box is a tile and nothing else: the card is 84px wide and the
    /// box's row is the size the pill lands on, which leaves no line to put a
    /// caption on. Wide, it adds the notice's own two-word name — see
    /// [`ToastKind::folded_label`] — which is the sentence the pill was
    /// carrying, reduced to as much of it as a 190px card can hold.
    ///
    /// The tile is the *wide* rail's 30px in both, which is the one place the
    /// folded rail does not scale its own icon up: 40px is what a navigation
    /// tile becomes when the rail folds, and this is not a navigation tile — it
    /// is the contents of a card, and the card is the same card at both widths.
    /// It is also what the box can hold: the row is
    /// [`metrics::ISLAND_BOX_ROW`], iced clips nothing, and a 40px tile would
    /// only fit once the box had finished growing — or not at all, once the
    /// label the folded rows now carry is taken into account.
    ///
    /// The whole box is a way into the page the offer is about, and hovering it
    /// gives the sentence back in full. Both are needed: the name is what the
    /// box can afford to say, and the tooltip is what the user may still want to
    /// know — which drive arrived, which version is out — long after the pill
    /// has gone.
    ///
    /// How much of that is shown is [`box_fill`]'s business rather than this
    /// one's, and it is asked for separately from the card's own fade because
    /// the two arrive at different times: the box is nearly full size before its
    /// row may be drawn at all.
    fn notice_box(toast: &Toast, skin: Skin, folded: bool, fold: f32) -> Element<'_, App> {
        let rising = skin.faded(box_fill(fold));
        let glyph = notice_glyph(toast.kind);
        let tile = metrics::NAV_ICON_TILE;
        let ink = metrics::NAV_GLYPH;

        // The tile is a settings row's leading tile, to the pixel: the same
        // `icon_tile` wash the rows of the 设备 tab wear, and the same ink —
        // `content()` is by definition the colour that sits on `regular()`.
        //
        // It was not, and that is worth writing down because the bug was
        // invisible in the most literal sense. The tile was filled with
        // `style::nav_tile(true, ..)` — the accent — and the glyph was drawn in
        // `rising.primary()`, the accent again: a filled purple square with a
        // purple glyph on it, so the box showed a coloured tile and no icon at
        // all. Nothing caught it because nothing here is wrong in a way a
        // compiler or a layout test can see.
        let mark = container(icons::icon(glyph, ink, rising.content()))
            .width(Length::Fixed(tile))
            .height(Length::Fixed(tile))
            .center_x(Length::Fixed(tile))
            .center_y(Length::Fixed(tile))
            .style(style::icon_tile(true, rising));

        // Two shapes, matching the two rails, and the centring is not the same
        // job in both.
        //
        // Wide, the row fills and the label takes what is left of it. Folded,
        // the tile *is* the box's content and has to be centred in it: a `Row`
        // packs its children from the start and has only a cross-axis
        // alignment, so a lone tile would sit against the box's left inner edge
        // — visible, because the navigation rows below are centred by their own
        // containers and the two lines would disagree. Measured on the `d40d839`
        // build with the rail folded: the tile's wash spans logical y 64..94
        // (30 tall, `NAV_ICON_TILE`) and sits on the rail's own centre line at
        // x = 54, i.e. centred rather than packed.
        //
        // The tile is `NAV_ICON_TILE` in *both* rails. The folded navigation
        // rows use the larger `NAV_ICON_TILE_FOLDED` because their tile stands
        // alone above a label; this box is 30 in a 34px row either way.
        let body: Element<'_, App> = if folded {
            container(mark)
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill)
                .into()
        } else {
            Row::with_children(vec![
                mark.into(),
                text(toast.kind.folded_label())
                    .size(13)
                    .font(rising.ui_font())
                    .color(rising.primary())
                    .width(Length::Fill)
                    .into(),
            ])
            .spacing(10.0)
            .align_y(Alignment::Center)
            .width(Length::Fill)
            .into()
        };

        // `Fill` on the button, not on the tile: a `Button` lays its content out
        // at the padding origin and has no alignment of its own, so a button
        // that shrank to its content would sit against the left of the box.
        let pressable = button(body)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(Padding::from([0.0, 0.0]))
            .style(style::nav(true, rising))
            .on_press_maybe(
                toast
                    .kind
                    .docks_to()
                    .map(|section| App::Session(Core::Navigate(section))),
            );

        widgets::tip(pressable.into(), toast.text.clone(), rising)
    }

    /// One of the rail's cards.
    ///
    /// The 2px stack spacing is the rows' own and is the same in both cards, so
    /// the rhythm inside them is unbroken from the first row of the rail to the
    /// last: what separates the groups is only ever the gap between the cards.
    fn rail_card<'a>(
        rows: Vec<Element<'a, App>>,
        skin: Skin,
        inset: Padding,
    ) -> Element<'a, App> {
        container(Column::with_children(rows).spacing(2.0))
            .width(Length::Fill)
            .padding(inset)
            .style(style::rail(skin))
            .into()
    }

    /// The 制作 heading: what is left of the rail's head once the fold switch
    /// moved into the title bar.
    ///
    /// Only the wide rail draws it — see [`Boot::rail`] — which is also why there
    /// is no folded branch left in here. The head used to centre the switch when
    /// the labels went, and now that the switch is gone there is nothing left for
    /// that branch to centre.
    ///
    /// `.nav-head{margin:4px 0 8px}` in the mock-up, which is what puts the first
    /// navigation row 27 pixels below the top of its card: 4 above the label, the
    /// label's own 17, 6 below it.
    fn rail_label<'a>(skin: Skin) -> Element<'a, App> {
        container(
            text(Section::PRODUCTION_LABEL)
                .size(12)
                .font(skin.ui_font())
                .color(skin.t40()),
        )
        .width(Length::Fill)
        .padding(Padding {
            top: 4.0,
            right: 2.0,
            bottom: 6.0,
            left: 10.0,
        })
        .into()
    }

    /// One navigation row.
    ///
    /// Two shapes and no more. The wide rail is a column of labelled rows; the
    /// folded one is a column of tiles, and since 折叠后文本 was removed there is
    /// no third form in between — a rail that kept its labels but not its width
    /// was two thirds of the way to unfolded for none of the benefit, so the two
    /// shapes are exactly the two widths.
    ///
    /// What a notice used to do to a row — a dot on the corner of the tile it
    /// pointed at — is gone with it: an offer now folds into the box at the head
    /// of the rail, which is a place of its own rather than a mark on somebody
    /// else's.
    fn nav_item(&self, section: Section, skin: Skin, folded: bool) -> Element<'_, App> {
        let chosen = self.session.section == section;
        let glyph = glyph_for(section);

        // The folded rail stacks the tile over the label, so its rows are taller
        // than the wide rail's fixed ones and the two shapes have their own pair
        // of numbers rather than one set scaled by how far the rail has folded.
        let (tile_size, glyph_size) = if folded {
            (metrics::NAV_ICON_TILE_FOLDED, metrics::NAV_GLYPH_FOLDED)
        } else {
            (metrics::NAV_ICON_TILE, metrics::NAV_GLYPH)
        };

        // A chosen row fills its tile with the accent and turns the glyph to the
        // accent's foreground — the same treatment the design gives a selected
        // navigation tile, and the reason the glyphs are drawn to a single
        // colour rather than carrying their own.
        let (tile_ink, label_colour) = if chosen {
            (skin.on_primary(), skin.primary())
        } else {
            (skin.content(), skin.t75())
        };

        let tile = container(icons::icon(glyph, glyph_size, tile_ink))
            .width(Length::Fixed(tile_size))
            .height(Length::Fixed(tile_size))
            .center_x(Length::Fixed(tile_size))
            .center_y(Length::Fixed(tile_size))
            .style(style::nav_tile(chosen, skin));

        let content: Element<'_, App> = if folded {
            // Tile over label, the pair centred: the folded rail reads as a
            // column of labelled tiles rather than a strip of anonymous ones.
            //
            // `Length::Fill` on the column is load-bearing rather than
            // decoration. `Button` has no content alignment of its own — its
            // `layout` is `padded`, which drops the child at the padding origin.
            // A shrinking column is therefore pinned to the *left* of the
            // button, and `align_x(Center)` only centres the tile against the
            // label inside that shrunken box. The tile ended up ~9px left of the
            // rail's centre line and the two cards disagreed by 2px, because
            // 「ISO 制作」 is wider than the tile while 「设置」 is narrower.
            // Filling makes the column span the button, so the centre line is
            // the button's own.
            let body = Column::with_children(vec![
                tile.into(),
                text(section.label())
                    .size(metrics::NAV_LABEL_FOLDED)
                    .font(skin.ui_font())
                    .color(label_colour)
                    .into(),
            ])
            .spacing(metrics::NAV_LABEL_GAP_FOLDED)
            .align_x(Alignment::Center)
            .width(Length::Fill);

            button(body)
                .width(Length::Fill)
                .padding(Padding::from([metrics::NAV_ROW_PAD_FOLDED, 4.0]))
                .style(style::nav(chosen, skin))
                .on_press(App::Session(Core::Navigate(section)))
                .into()
        } else {
            // The contents are centred in the row, and that is a fix rather than
            // a flourish.
            //
            // A `Button` has no alignment of its own: `layout::padded` drops its
            // content at the padding origin, so a 30px tile in a 44px row sat on
            // the row's top edge with fourteen pixels of nothing under it. It only
            // showed on the chosen row — the one row whose wash is visible — where
            // the highlight read as having been pasted onto a row too tall for it.
            // Centring the contents means the container has to be the thing that
            // does it, because a `Row` has no say in where it sits inside its
            // parent.
            button(
                container(
                    Row::with_children(vec![
                        tile.into(),
                        text(section.label())
                            .size(14)
                            .font(skin.ui_font())
                            .color(label_colour)
                            .into(),
                    ])
                    .spacing(10.0)
                    .align_y(Alignment::Center),
                )
                .width(Length::Fill)
                .height(Length::Fill)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .height(Length::Fixed(metrics::NAV_ROW_HEIGHT))
            .padding(Padding::from([0.0, 8.0]))
            .style(style::nav(chosen, skin))
            .on_press(App::Session(Core::Navigate(section)))
            .into()
        };

        content
    }

    /// The small tab above the pinned group.
    ///
    /// Two forms, matching the rail's two widths: a label-only tile folded, and
    /// a two-line row with a badge when there is room for the headline and its
    /// detail.
    fn update_tab(&self, tip: UpdateTip, skin: Skin, folded: bool) -> Element<'_, App> {
        let headline = tip.headline();
        let detail = tip.detail(&self.session.state);

        let badge = container(Space::new(Length::Fill, Length::Fill))
            .width(Length::Fixed(7.0))
            .height(Length::Fixed(7.0))
            .style(style::dot(skin.primary()));

        let icon = || icons::icon(Glyph::Update, metrics::UPDATE_GLYPH, skin.primary());

        let body: Element<'_, App> = if folded {
            // A tile's worth of the same offer: one glyph, centred in the rail's
            // own column. The label it would carry has nowhere to go — this is
            // the one item in the folded rail whose name is longer than the rail
            // is wide — so it keeps the glyph and says the rest on hover, the
            // same trade the head box makes.
            button(
                Column::with_children(vec![icon()])
                    .align_x(Alignment::Center)
                    .width(Length::Fill),
            )
            .width(Length::Fill)
            .padding(Padding::from([metrics::UPDATE_PAD_FOLDED, 0.0]))
            .style(style::tinted(skin))
            .on_press(App::OpenUpdate)
            .into()
        } else {
            // A button rather than a plain container: the tab is the only way
            // into the upgrade offer, so it has to be pressable.
            button(
                row![
                    icon(),
                    Column::with_children(vec![
                        text(headline)
                            .size(13)
                            .font(skin.ui_font())
                            .color(skin.primary())
                            .into(),
                        text(detail)
                            .size(11)
                            .font(skin.ui_font())
                            .color(skin.primary_alpha(0.72))
                            .into(),
                    ])
                    .spacing(2.0)
                    .width(Length::Fill),
                    badge
                ]
                .spacing(9.0)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding(Padding::from([8.0, 9.0]))
            .style(style::tinted(skin))
            .on_press(App::OpenUpdate)
            .into()
        };

        body
    }

    // --- the dialog layer ---------------------------------------------------

    fn overlay(&self, skin: Skin) -> Element<'_, App> {
        // Only the scrim fades. Passing `skin.faded(amount)` into `pages::dialog`
        // changed every text, icon and button colour on every frame of the
        // entrance, forcing the whole dialog subtree to re-layout and repaint
        // alongside the underlying page's own fade.
        let amount = self.dialog_fade.current;

        let panel = pages::dialog(self.session.dialog.as_ref(), skin);

        let shell = container(panel)
            .width(Length::Fixed(metrics::DIALOG_WIDTH))
            .style(style::dialog_arriving(skin, amount));

        container(shell)
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .style(style::scrim(skin, amount))
            .into()
    }
}

/// Runs the certificate tool and returns what it said.
///
/// Blocking by nature — it starts `Bin\tools\efi_status.exe` and waits for it —
/// which is exactly why this is a free function handed to `Task::perform`
/// rather than a call made from `update`. Elevation is not arranged from here:
/// the tool relaunches *itself* through `runas` when it needs to, and the
/// answer from that copy goes to a console this side cannot read, so
/// `panda_core::signature` reports the refusal instead.
async fn query_signature() -> panda_core::signature::Report {
    panda_core::signature::run()
}

/// One of the two window buttons. `close` is the only place in the interface
/// where hovering turns a control red, because it is the only control that ends
/// the program.
fn chrome_button<'a>(
    glyph: Glyph,
    message: App,
    close: bool,
    skin: Skin,
) -> Element<'a, App> {
    button(icons::icon(glyph, 12.0, skin.t60()))
        .width(Length::Fixed(metrics::WINDOW_BUTTON_W))
        .height(Length::Fixed(metrics::WINDOW_BUTTON_H))
        .padding(Padding::from([0.0, 0.0]))
        .style(style::chrome(close, skin))
        .on_press(message)
        .into()
}

/// The rail's fold switch, which lives in the title bar — see [`Boot::title_bar`]
/// for why.
///
/// The glyph shows where the rail is *going*, not where it is: a chevron pointing
/// away from the rail when it is folded, one pointing back into it when it is
/// open. The 24px box and the 14px glyph are the sizes it had at the head of the
/// rail, and the 7px corner radius is the one the design gives a small control.
fn fold_button<'a>(folded: bool, skin: Skin) -> Element<'a, App> {
    let glyph = if folded {
        Glyph::FoldForward
    } else {
        Glyph::FoldBack
    };

    button(icons::icon(glyph, 14.0, skin.t50()))
        .width(Length::Fixed(24.0))
        .height(Length::Fixed(24.0))
        .padding(Padding::from([0.0, 0.0]))
        .style(style::button(Kind::Plain, skin.radius(7.0), skin))
        .on_press(App::Session(Core::ToggleSidebarFold))
        .into()
}

// The head box's geometry — its height, its inset, how much room that leaves and
// when its contents may be drawn — lives in `panda_core::motion` rather than
// here. It is arithmetic rather than painting, and this crate is the one that
// cannot be compiled on the machine it is being written on: `panda-app`'s only
// compiler is CI, so anything that lives here gets one chance per build to be
// right. `motion` is covered by the same `cargo test` as the rest of the core.

/// The 灵动通知 while it is unfolded: a pill floating over the top of the content
/// column, on its way into the box at the head of the rail.
///
/// It *flies*, and that is the whole difficulty: iced has no transform to move a
/// subtree with, so the journey is made by interpolating the numbers that decide
/// where it is and how big it is — the left padding, the top padding and the
/// width — against the same clock that fades it. `rail` is the *current* rail
/// width rather than the target, so folding the rail and raising a notice in the
/// same breath cannot put the pill through the rail on its way out.
///
/// **The contents leave before the surface does, and that is the fix.** The
/// first version of this faded the whole pill on `1 − fold`, which meant that
/// for the whole 0.18s the sentence was still in a box that was narrowing under
/// it: at 360px it is one line, at about 240 it wraps to two, and at the folded
/// width it is three or four, so the surface grew *taller* as it shrank
/// sideways. Frames of a sentence re-wrapping are what "收缩动画做得太差" looked
/// like. So the body is a fixed height — see [`metrics::ISLAND_BODY`] — and the
/// things inside it fade on a much faster curve than the surface: with
/// `1 − fold^0.6` the text is down to a third of its colour before the pill has
/// given up half its width, and the last stretch of the gesture is an empty card
/// closing on the box, which is what it should look like.
///
/// The two ends are rectangles rather than approximate ones, and both are named
/// edges of the layout rather than numbers invented here: at `fold == 0` the
/// pill's left edge is the content column's, and at `fold == 1` it is the rail's,
/// where the head box starts. Its outer height is the box's outer height at both,
/// and the width ends on the rail's. See [`motion::pill`] — including why the
/// container below must *not* centre its contents.
fn island_pill<'a>(
    toast: &'a Toast,
    skin: Skin,
    arrive: f32,
    fold: f32,
    rail: f32,
) -> Element<'a, App> {
    let fold = fold.clamp(0.0, 1.0);

    // Where it is, and how wide, in one value — see [`motion::pill`]. Both ends
    // are numbers the layout already uses: unfolded it sits over the content
    // column, level with the top of the page; folded it sits exactly on the
    // rail's head box, at the width the box's card has.
    let place = motion::pill(fold, rail);

    // Three curves, and they are three different things rather than one with a
    // fudge factor.
    //
    // * `surface` is how much of the *card* is left. Squared, so the last third
    //   of the gesture is spent on a surface that is already nearly gone, and the
    //   box coming up behind it — on `fold²`, the exact complement — has the
    //   frame to itself by the time the two are the same rectangle.
    // * `contents` is the sentence, the action and the close glyph. Below the
    //   surface's curve everywhere except at the two ends, which is what makes
    //   the pill look emptied rather than squeezed.
    // * and the entrance multiplies both, because it is the same kind of
    //   quantity: `faded` is a colour blend, so two amounts of it compose by
    //   multiplying. It is a no-op at 1.0, which is the settled case.
    //
    // The two are complements — `surface + box_rise == 1` at every point, which
    // `panda_core::motion` asserts — so the pill and the box crossfade rather
    // than doubling up or leaving a gap.
    let surface = motion::surface_fade(fold);
    let contents = motion::contents_fade(fold);

    let showing = (arrive.clamp(0.0, 1.0) * contents).clamp(0.0, 1.0);
    let visible = (arrive.clamp(0.0, 1.0) * surface).clamp(0.0, 1.0);
    let arriving = skin.faded(visible);
    let writing = skin.faded(showing);

    let text_colour = if toast.is_error {
        writing.caution()
    } else {
        writing.title()
    };

    let badge = container(Space::new(Length::Fill, Length::Fill))
        .width(Length::Fixed(7.0))
        .height(Length::Fixed(7.0))
        .style(style::dot(if toast.is_error {
            writing.caution()
        } else {
            writing.success()
        }));

    let mut parts: Vec<Element<'a, App>> = vec![
        badge.into(),
        // The sentence is the one part of this row that is allowed to be
        // squeezed, and it is the only one that may be a `Fill` — which is not
        // the same as saying it is the widest. iced hands each child of a row
        // whatever is *left* of that row and never reserves room for the ones
        // after it (`layout::flex::resolve` resolves the non-`Fill` children in
        // order, shrinking `available` as it goes), so a `Shrink` sentence eats
        // the whole row and everything behind it is laid out in nothing:
        //
        // * the offer's 14px side padding was clamped to the last four pixels
        //   by `Padding::fit`, leaving a 4×32 accent bar with its label squeezed
        //   to zero width — the "button" in the report;
        // * and the close glyph's `Fixed(22)` box resolved against a *negative*
        //   remainder, which `Limits::width` clamps to zero, so it vanished.
        //
        // `Fill` defers the sentence to the end of that pass, by which point the
        // fixed boxes have been measured and the row knows what is left over. It
        // is the same arrangement `widgets::notice_with` has always used for its
        // sentence, and the reason a long message makes the pill *taller* rather
        // than making the controls beside it disappear — which the fixed body
        // then turns into "makes the sentence wrap" instead.
        text(toast.text.clone())
            .size(13)
            .font(writing.ui_font())
            .color(text_colour)
            .width(Length::Fill)
            .into(),
    ];

    // The offer, when the message has one. It is an ordinary button inside the
    // pill's own `mouse_area`, which is safe: iced hands a press to the innermost
    // widget that captures it, so pressing the button cannot also dismiss the
    // notice underneath it.
    if let Some(action) = toast.action {
        parts.push(
            widgets::action_inline(
                action.label(),
                None,
                Kind::Primary,
                Length::Shrink,
                writing,
                Some(App::Session(action.message())),
            )
            .into(),
        );
    }

    // A way out that is not the whole pill. Ten seconds is a long time to hold a
    // sentence you have already read, and pressing the message itself is how the
    // *wait* is skipped rather than how the notice is answered — which is a
    // distinction nobody should have to learn.
    //
    // The icon is given a `Fill` box to sit in before it meets the button: a
    // `Button` lays its content out through `layout::padded`, which drops it at
    // the padding origin and offers no `align_x` of its own, so a plain
    // `button(icons::icon(..))` would pin an 11px glyph to the top-left of a
    // 22px box. Same reason `nav_item` wraps its tile — see the comment there.
    parts.push(
        button(
            container(icons::icon(Glyph::Close, 11.0, writing.t50()))
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill),
        )
        .width(Length::Fixed(22.0))
        .height(Length::Fixed(22.0))
        .padding(Padding::from([0.0, 0.0]))
        .style(style::button(Kind::Plain, writing.radius(11.0), writing))
        .on_press(App::Session(Core::DismissToast))
        .into(),
    );

    // The body's height is fixed and its side padding closes up as it narrows.
    //
    // `Container::height` is the box *including* its padding, so the fixed
    // number is the writing plus the pill's own 10px above and below —
    // [`metrics::ISLAND_BODY`] is the writing, not the card. The number comes
    // from [`motion::pill_body_height`], which is the same expression the head
    // box's outer height is built from, so the two rectangles cannot drift.
    // The contents are centred inside it by `align_y`, which is not decoration
    // either: the container's default is the top, and a one-line notice would
    // otherwise sit against the top of a box sized for two.
    //
    // The side padding is 18px when the pill is over the content column and the
    // head box's own 10px inset when it has landed, interpolated on the fold.
    // Left at 18 the contents would be laid out in a negative width on the last
    // frames and iced would clamp them to nothing — invisible, but the kind of
    // invisible that means the layout has been asked for something impossible,
    // and it makes the pill's last frame a different shape from the box's first.
    let bar = container(Row::with_children(parts).spacing(10.0).align_y(Alignment::Center))
        .width(Length::Fill)
        .height(Length::Fixed(place.height()))
        .align_y(Alignment::Center)
        .padding(Padding::from([metrics::ISLAND_BOX_INSET, place.side]))
        .style(style::island(arriving, visible));

    // The overlay is where `place.left` *is* the pill's left edge, and that is a
    // requirement rather than a detail of this container.
    //
    // `align_x` is left unset — iced's default is `Horizontal::Left` — and it has
    // to stay that way. This container spans the whole window and the pill is a
    // fixed-width child, so which alignment it uses decides whether the padding is
    // a *position* or the edge of a centring window. With `align_x(Center)` it is
    // the latter, and the folded end of the gesture then lands wherever the
    // remaining width happens to halve to: measured on a real window, 426.9px from
    // the left edge where [`motion::pill`] asked for 202 — the middle of the
    // content, while the box it is supposed to fold into is at 12..202. See the
    // note on [`motion::pill`].
    //
    // `align_y(Start)` is the same kind of statement vertically: it puts the pill
    // at `place.top` rather than centring it in a full-height container.
    container(
        container(mouse_area(bar).on_press(App::Session(Core::DismissToast)))
            .width(Length::Fixed(place.width)),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .align_y(Alignment::Start)
    .padding(Padding {
        top: place.top,
        right: metrics::BODY_PADDING,
        bottom: 0.0,
        left: place.left,
    })
    .into()
}

/// The navigation glyph for a section.
pub fn glyph_for(section: Section) -> Glyph {
    match section {
        Section::Home => Glyph::Home,
        Section::Usb => Glyph::Usb,
        Section::Iso => Glyph::Disc,
        Section::Local => Glyph::Drive,
        Section::Settings => Glyph::Gear,
        Section::About => Glyph::Info,
    }
}

// --- tests ------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    /// Every amount [`Boot::animating`] names has to be advanced by
    /// [`App::Tick`], and for two of them that was not true.
    ///
    /// The failure was as quiet as they come. A notice's entrance is painted
    /// through `Skin::faded`, and `faded(0)` is not "invisible" in the sense of
    /// a widget that is missing: every opaque colour in the palette comes back
    /// equal to the page's own background — that is how the blend fades
    /// something out, since the renderer has no opacity to spend — so the pill
    /// was still laid out, still the right size and still in the right place,
    /// and simply had no colour of its own. The one thing legible on it was the
    /// single glyph drawn in a tone rather than in a palette colour. Meanwhile
    /// `animating` was asking for frames sixty times a second, so the clock ran
    /// with nobody listening to it.
    ///
    /// Asserting on the amounts rather than on a rendering is deliberate: this
    /// is the layer the bug was in, and the only layer a test can reach.
    #[test]
    fn a_tick_advances_every_amount_the_clock_runs_for() {
        let (mut boot, _) = Boot::start();

        // The clock is what is under test, so the easing has to be on. Turned
        // off, `update` snaps every amount to its target on the way out, and a
        // snap hides a missing step exactly as well as it hides the animation.
        boot.session.prefs.animate = true;

        // Start from a quiet session. `Session::new` can raise a notice of its
        // own — a machine missing a tool it needs, say — and `sync_notice`
        // answers one arriving by restarting the entrance and pinning the fold
        // back to zero, after the amounts below are set and before the tick,
        // which is precisely the step under test.
        boot.session.toast = None;
        boot.sync_notice();

        // Every quantity `animating` names, out of its resting place at once.
        //
        // `rail` is the one left out, and it has to be: `update` re-reads its
        // target from the saved preferences after every message, so a target
        // set here would be gone before the tick below. It starts settled at
        // the saved width, and the fold it would be animating is what the last
        // entry covers.
        boot.fade.restart();
        boot.dialog_fade.restart();
        boot.theme.restart();
        boot.notice.arrive.restart();
        boot.notice.fold.target = 1.0;

        // A stopped clock, so the step under test is a whole tick rather than
        // the microseconds between two calls in a row: `Ease::step` closes a
        // fraction of the gap proportional to the time it is handed, and handed
        // nothing it closes nothing.
        boot.frame = None;

        let before = [
            boot.fade.current,
            boot.dialog_fade.current,
            boot.theme.current,
            boot.notice.arrive.current,
            boot.notice.fold.current,
        ];
        assert!(
            before.iter().all(|value| *value == 0.0),
            "every amount should have been put back to nothing: {before:?}"
        );

        let _ = boot.update(App::Tick(Instant::now()));

        let after = [
            boot.fade.current,
            boot.dialog_fade.current,
            boot.theme.current,
            boot.notice.arrive.current,
            boot.notice.fold.current,
        ];

        // Named in the order of the arrays, so a failure says which one.
        const NAMES: [&str; 5] = [
            "fade",
            "dialog_fade",
            "theme",
            "notice.arrive",
            "notice.fold",
        ];

        for ((name, before), after) in NAMES.iter().zip(before).zip(after) {
            assert!(
                after > before,
                "`{name}` did not move on a tick: {before} -> {after}"
            );
        }
    }

    #[test]
    fn a_dialog_never_runs_alongside_a_page_colour_fade() {
        let (mut boot, _) = Boot::start();
        boot.session.prefs.animate = true;
        boot.session.dialog = None;
        boot.dialog_open = false;
        boot.fade.restart();

        // Raising a dialog mid page-fade snaps the page settled.
        let _ = boot.update(App::Session(Core::Begin(JobKind::LocalInstall)));
        assert!(boot.session.dialog.is_some());
        assert_eq!(boot.fade.current, boot.fade.target);

        // Navigating to another page while the dialog is still up also leaves
        // the page settled rather than restarting its fade behind the scrim.
        boot.fade.restart();
        boot.skip_page_fade_once = true;
        let _ = boot.update(App::Session(Core::Navigate(Section::Iso)));
        assert_eq!(boot.fade.current, boot.fade.target);
        assert!(!boot.skip_page_fade_once);
    }

    // The head box's geometry is asserted in `panda_core::motion`, which the
    // local test suite can actually run — see
    // `the_box_always_has_exactly_the_room_it_claims` and its neighbours. Two
    // copies of the same sweep, one of them in a crate that only CI can compile,
    // is one copy more than the invariant needs and one place for it to rot.
}
