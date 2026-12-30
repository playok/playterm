//! Keeps Windows from going to sleep (and optionally turning the screen off) while sessions are
//! connected, so idle connections are not dropped. Closing the lid or choosing Sleep still works:
//! this only stops the idle timers.
//!
//! The screen saver is another matter: execution states do not stop it. [`ScreenSaverGuard`]
//! keeps it away by reporting a zero-distance mouse move when the PC has been idle for a while.
//!
//! On Windows both pause while the lid is closed and no external display is in use. A laptop set
//! to do nothing when its lid closes would otherwise stay awake, and get hot, in a bag.

use playterm_config::PreventSleep;

pub const SLEEP_SUPPORTED: bool = cfg!(windows);
pub const SCREENSAVER_SUPPORTED: bool = cfg!(any(windows, target_os = "macos"));

/// What is to be held off.
#[cfg(any(windows, test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Hold {
    sleep: PreventSleep,
    screensaver: bool,
}

#[cfg(any(windows, test))]
impl Hold {
    const NOTHING: Self = Self { sleep: PreventSleep::Off, screensaver: false };

    /// What to hold off with the lid as it is: nothing once it is closed, unless the PC is being
    /// used on an external display (only looked up when it matters).
    fn with_lid(self, closed: bool, external_display: impl FnOnce() -> bool) -> Self {
        if self != Self::NOTHING && closed && !external_display() { Self::NOTHING } else { self }
    }
}

/// Whether a DISPLAYCONFIG_VIDEO_OUTPUT_TECHNOLOGY is a display outside the laptop. Built-in
/// panels are not, nor are virtual displays, which nobody looks at.
#[cfg(any(windows, test))]
fn is_external(technology: i32) -> bool {
    const LVDS: i32 = 6;
    const DISPLAYPORT_EMBEDDED: i32 = 11;
    const UDI_EMBEDDED: i32 = 13;
    const INDIRECT_VIRTUAL: i32 = 17;
    const INTERNAL: i32 = i32::MIN;
    !matches!(technology, LVDS | DISPLAYPORT_EMBEDDED | UDI_EMBEDDED | INDIRECT_VIRTUAL | INTERNAL)
}

#[derive(Default)]
pub struct SleepGuard {
    current: Option<PreventSleep>,
}

impl SleepGuard {
    /// Asks for `want` (`Off` releases the request). Only does something when it changes.
    pub fn set(&mut self, want: PreventSleep) {
        if self.current != Some(want) {
            #[cfg(windows)]
            windows::update(|state| state.want.sleep = want);
            self.current = Some(want);
        }
    }

    /// Whether sleep is being held off (on Windows, while the lid is open).
    pub fn active(&self) -> bool {
        SLEEP_SUPPORTED && matches!(self.current, Some(PreventSleep::System | PreventSleep::Display))
    }
}

/// While on, the screen saver (and the idle lock and screen-off that come with it) never starts.
#[derive(Default)]
pub struct ScreenSaverGuard {
    #[cfg(windows)]
    on: bool,
    #[cfg(target_os = "macos")]
    assertion: Option<u32>,
    #[cfg(target_os = "macos")]
    requested: bool,
}

#[cfg(windows)]
impl ScreenSaverGuard {
    pub fn set(&mut self, on: bool) {
        if self.on != on {
            self.on = on;
            windows::update(|state| state.want.screensaver = on);
        }
    }

    pub fn active(&self) -> bool {
        self.on
    }
}

/// One thread does the work for both guards. Not the UI thread: it may draw no more frames once
/// the lid is closed, and an execution state can only be cleared by the thread that set it.
#[cfg(windows)]
mod windows {
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};
    use std::sync::{Condvar, Mutex, MutexGuard, Once, PoisonError};
    use std::time::Duration;

    use playterm_config::PreventSleep;
    use windows_sys::Win32::Devices::Display::{
        DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO, GetDisplayConfigBufferSizes, QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig,
    };
    use windows_sys::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS};
    use windows_sys::Win32::System::Power::{
        DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, POWERBROADCAST_SETTING,
        PowerSettingRegisterNotification, SetThreadExecutionState,
    };
    use windows_sys::Win32::System::SystemInformation::GetTickCount;
    use windows_sys::Win32::System::SystemServices::GUID_LIDSWITCH_STATE_CHANGE;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetLastInputInfo, INPUT, INPUT_MOUSE, LASTINPUTINFO, MOUSEEVENTF_MOVE, SendInput,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{DEVICE_NOTIFY_CALLBACK, PBT_POWERSETTINGCHANGE};

    use super::{Hold, is_external};

    /// How often the idle time, and with the lid closed the displays, are checked.
    const CHECK: Duration = Duration::from_secs(10);
    /// Idle time after which a nudge is sent. With [`CHECK`] this stays under a minute, the
    /// shortest screen saver timeout Windows offers.
    const IDLE: Duration = Duration::from_secs(30);

    #[derive(Clone, Copy, PartialEq, Eq)]
    pub struct State {
        pub want: Hold,
        /// Stays false on a PC without a lid.
        lid_closed: bool,
    }

    static STATE: Mutex<State> = Mutex::new(State { want: Hold::NOTHING, lid_closed: false });
    static CHANGED: Condvar = Condvar::new();

    fn state() -> MutexGuard<'static, State> {
        STATE.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Changes the state and has the thread act on it; starts the thread once it has work.
    pub fn update(change: impl FnOnce(&mut State)) {
        static START: Once = Once::new();
        let mut state = state();
        change(&mut state);
        let idle = state.want == Hold::NOTHING;
        drop(state);
        CHANGED.notify_all();
        if !idle {
            START.call_once(|| {
                if let Err(e) = std::thread::Builder::new().name("power-guard".into()).spawn(run) {
                    log::warn!("power guard thread: {e}");
                }
            });
        }
    }

    fn run() {
        watch_lid();
        let mut sleep = PreventSleep::Off;
        let mut paused = false;
        loop {
            let seen = *state();
            let hold = seen.want.with_lid(seen.lid_closed, external_display);
            if paused != (hold != seen.want) {
                paused = !paused;
                log::info!("sleep / screen saver prevention {}", if paused { "paused: lid closed" } else { "resumed" });
            }
            if hold.sleep != sleep {
                sleep = hold.sleep;
                apply(sleep);
            }
            if hold.screensaver && idle_time() >= IDLE {
                nudge();
            }
            // Until the next check, or at once when something has changed since `seen`.
            drop(CHANGED.wait_timeout_while(state(), CHECK, |now| *now == seen));
        }
    }

    /// Has Windows report the lid: its state now, and every change. Lasts as long as the process.
    fn watch_lid() {
        let recipient = DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS { Callback: Some(lid_changed), Context: null_mut() };
        let mut handle = null_mut();
        // SAFETY: the parameters live through the call, the callback is a plain function that
        // uses no context, and `handle` is writable.
        let status = unsafe {
            PowerSettingRegisterNotification(
                &GUID_LIDSWITCH_STATE_CHANGE,
                DEVICE_NOTIFY_CALLBACK,
                (&raw const recipient).cast_mut().cast(),
                &mut handle,
            )
        };
        if status != ERROR_SUCCESS {
            log::warn!("Could not watch the lid: error {status}");
        }
    }

    unsafe extern "system" fn lid_changed(_context: *const c_void, kind: u32, setting: *const c_void) -> u32 {
        if kind == PBT_POWERSETTINGCHANGE && !setting.is_null() {
            let setting: *const POWERBROADCAST_SETTING = setting.cast();
            // SAFETY: for this event Windows passes a POWERBROADCAST_SETTING followed by its data,
            // for the lid a u32 (0: closed). Read unaligned, as `Data` is declared as bytes.
            let lid = unsafe {
                ((*setting).DataLength as usize >= size_of::<u32>()).then(|| (&raw const (*setting).Data).cast::<u32>().read_unaligned())
            };
            if let Some(lid) = lid {
                state().lid_closed = lid == 0;
                CHANGED.notify_all();
            }
        }
        ERROR_SUCCESS
    }

    /// Whether the desktop is shown on a display outside the laptop. No if that cannot be told:
    /// with the lid closed, letting the PC sleep is the safe side.
    fn external_display() -> bool {
        // The displays may change between the two calls: then the buffers are too small.
        for _ in 0..3 {
            let (mut paths, mut modes) = (0, 0);
            // SAFETY: both counts are writable.
            if unsafe { GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut paths, &mut modes) } != ERROR_SUCCESS {
                return false;
            }
            let mut path = vec![DISPLAYCONFIG_PATH_INFO::default(); paths as usize];
            let mut mode = vec![DISPLAYCONFIG_MODE_INFO::default(); modes as usize];
            // SAFETY: the buffers hold as many elements as the counts say.
            let status = unsafe {
                QueryDisplayConfig(
                    QDC_ONLY_ACTIVE_PATHS,
                    &mut paths,
                    path.as_mut_ptr(),
                    &mut modes,
                    mode.as_mut_ptr(),
                    null::<i32>().cast_mut(),
                )
            };
            match status {
                ERROR_SUCCESS => return path.iter().take(paths as usize).any(|p| is_external(p.targetInfo.outputTechnology)),
                ERROR_INSUFFICIENT_BUFFER => {}
                _ => return false,
            }
        }
        false
    }

    /// Time since the last keyboard or mouse input anywhere on the desktop.
    fn idle_time() -> Duration {
        let mut info = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
        // SAFETY: `info` is a valid LASTINPUTINFO with cbSize set.
        if unsafe { GetLastInputInfo(&mut info) } == 0 {
            return Duration::ZERO;
        }
        // SAFETY: plain query. Both are 32-bit tick counts, so wrapping subtraction is right.
        let now = unsafe { GetTickCount() };
        Duration::from_millis(now.wrapping_sub(info.dwTime).into())
    }

    /// A mouse "move" of zero distance: resets the idle timer, the pointer stays where it is.
    fn nudge() {
        let mut input = INPUT { r#type: INPUT_MOUSE, ..Default::default() };
        input.Anonymous.mi.dwFlags = MOUSEEVENTF_MOVE;
        // SAFETY: one fully initialized INPUT, with its size.
        if unsafe { SendInput(1, &input, size_of::<INPUT>() as i32) } != 1 {
            // Fails on the lock screen or a UAC prompt, where it is not needed anyway.
            log::debug!("SendInput failed");
        }
    }

    fn apply(want: PreventSleep) {
        let flags = match want {
            PreventSleep::Off => ES_CONTINUOUS,
            PreventSleep::System => ES_CONTINUOUS | ES_SYSTEM_REQUIRED,
            PreventSleep::Display => ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED,
        };
        // SAFETY: plain call; the state belongs to this thread and ends with it.
        if unsafe { SetThreadExecutionState(flags) } == 0 {
            log::warn!("SetThreadExecutionState({flags:#x}) failed");
        }
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use super::ScreenSaverGuard;
    use core_foundation::base::TCFType;
    use core_foundation::string::{CFString, CFStringRef};

    #[link(name = "IOKit", kind = "framework")]
    unsafe extern "C" {
        fn IOPMAssertionCreateWithName(kind: CFStringRef, level: u32, name: CFStringRef, id: *mut u32) -> i32;
        fn IOPMAssertionRelease(id: u32) -> i32;
    }

    impl ScreenSaverGuard {
        pub fn set(&mut self, on: bool) {
            if self.requested == on {
                return;
            }
            self.requested = on;
            if on {
                let kind = CFString::new("PreventUserIdleDisplaySleep");
                let name = CFString::new("PlayTerm screen saver prevention");
                let mut id = 0;
                // SAFETY: the strings live through the call and id is writable.
                let status = unsafe { IOPMAssertionCreateWithName(kind.as_concrete_TypeRef(), 255, name.as_concrete_TypeRef(), &mut id) };
                if status == 0 {
                    self.assertion = Some(id);
                } else {
                    log::warn!("Could not prevent display idle: {status:#x}");
                }
            } else if let Some(id) = self.assertion.take() {
                // SAFETY: this guard owns the assertion from the successful create call.
                unsafe { IOPMAssertionRelease(id) };
            }
        }

        pub fn active(&self) -> bool {
            self.assertion.is_some()
        }
    }

    impl Drop for ScreenSaverGuard {
        fn drop(&mut self) {
            self.set(false);
        }
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
impl ScreenSaverGuard {
    pub fn set(&mut self, _on: bool) {}

    pub fn active(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_closed_lid_pauses_both_unless_an_external_display_is_used() {
        for sleep in [PreventSleep::Off, PreventSleep::System, PreventSleep::Display] {
            for screensaver in [false, true] {
                let want = Hold { sleep, screensaver };
                assert_eq!(want.with_lid(true, || false), Hold::NOTHING);
                assert_eq!(want.with_lid(true, || true), want, "docked");
                assert_eq!(want.with_lid(false, || panic!("not looked up with the lid open")), want);
            }
        }
    }

    #[test]
    fn built_in_and_virtual_displays_are_not_external() {
        // LVDS, embedded DisplayPort, embedded UDI, virtual, internal.
        for built_in in [6, 11, 13, 17, i32::MIN] {
            assert!(!is_external(built_in), "{built_in}");
        }
        // Other, VGA, DVI, HDMI, DisplayPort, Miracast, USB display adapter, USB4 tunnel.
        for external in [-1, 0, 4, 5, 10, 15, 16, 18] {
            assert!(is_external(external), "{external}");
        }
    }
}
