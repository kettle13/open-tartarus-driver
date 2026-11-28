// Mouse-button output for remapped keys (fork addition): plain left/right
// click (held for as long as the key is held) and auto-repeat left/right
// click (clicks repeatedly at `[mouse] repeat_rate` clicks/sec while an
// analog key is held). Pure user-mode `SendInput` — the same mechanism the
// keyboard path already uses, no kernel driver involved.
//
// The keymap stores every assignment as a VIRTUAL_KEY (config, configui and
// the analog loop all pass VIRTUAL_KEY around), so the four mouse actions
// are encoded as VIRTUAL_KEY values too, and `classify()` is the one place
// that tells them apart from ordinary keys:
//   - MOUSE_LEFT / MOUSE_RIGHT use Windows' own VK_LBUTTON/VK_RBUTTON codes.
//   - MOUSE_LEFT_REPEAT / MOUSE_RIGHT_REPEAT use 0x0A/0x0B, which Windows
//     documents as "Reserved" (never produced by a real keyboard), so they
//     can't collide with a real key.
// None of these four is ever sent as a keyboard event: send_key() in main.rs
// routes them here first.
//
// Repeat only runs on the analog-key path (process_key_depths), which is
// the only path driven by a loop that can tick a timer. Assigned anywhere
// else (D-pad, wheel, middle-click), a *_REPEAT value behaves like its plain
// counterpart instead (held while held).

use crate::NUM_KEYS;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_RIGHTDOWN,
    MOUSEEVENTF_RIGHTUP, MOUSEINPUT, VIRTUAL_KEY, VK_LBUTTON, VK_RBUTTON,
};

pub const VK_MOUSE_LEFT: VIRTUAL_KEY = VK_LBUTTON;
pub const VK_MOUSE_RIGHT: VIRTUAL_KEY = VK_RBUTTON;
pub const VK_MOUSE_LEFT_REPEAT: VIRTUAL_KEY = VIRTUAL_KEY(0x0A);
pub const VK_MOUSE_RIGHT_REPEAT: VIRTUAL_KEY = VIRTUAL_KEY(0x0B);

/// Clicks per second used when config.toml has no `[mouse] repeat_rate`.
pub const DEFAULT_REPEAT_RATE: u8 = 20;
/// Accepted range for `[mouse] repeat_rate`.
pub const MIN_REPEAT_RATE: u8 = 1;
pub const MAX_REPEAT_RATE: u8 = 50;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Button {
    Left,
    Right,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Output {
    Key(VIRTUAL_KEY),
    Mouse(Button),
    MouseRepeat(Button),
}

pub fn classify(vk: VIRTUAL_KEY) -> Output {
    match vk {
        VK_MOUSE_LEFT => Output::Mouse(Button::Left),
        VK_MOUSE_RIGHT => Output::Mouse(Button::Right),
        VK_MOUSE_LEFT_REPEAT => Output::MouseRepeat(Button::Left),
        VK_MOUSE_RIGHT_REPEAT => Output::MouseRepeat(Button::Right),
        other => Output::Key(other),
    }
}

pub fn send_button(button: Button, up: bool) {
    let flags = match (button, up) {
        (Button::Left, false) => MOUSEEVENTF_LEFTDOWN,
        (Button::Left, true) => MOUSEEVENTF_LEFTUP,
        (Button::Right, false) => MOUSEEVENTF_RIGHTDOWN,
        (Button::Right, true) => MOUSEEVENTF_RIGHTUP,
    };
    let input = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT { dx: 0, dy: 0, mouseData: 0, dwFlags: flags, time: 0, dwExtraInfo: 0 },
        },
    };
    unsafe {
        SendInput(&[input], std::mem::size_of::<INPUT>() as i32);
    }
}

// ---------------------------------------------------------------------------
// Auto-repeat engine
// ---------------------------------------------------------------------------
//
// Each click is a down edge followed by an up edge half a period later
// (50% duty), rather than a down+up pair sent back-to-back: a game that
// samples button state once per frame/tick could miss a press and release
// that both land between two samples. At the default 20 clicks/s that's
// down for 25 ms, up for 25 ms.
//
// Kept as a plain struct that returns the edges to send (instead of calling
// SendInput itself) so the timing logic is unit-testable; the global
// wrappers below do the actual sending.

#[derive(Clone, Copy)]
struct Repeat {
    button: Button,
    is_down: bool,
    half_period: Duration,
    next_toggle: Instant,
}

pub struct RepeatEngine {
    slots: [Option<Repeat>; NUM_KEYS],
}

/// (button, is_up) edges the caller should send, in order.
pub type Edges = Vec<(Button, bool)>;

fn half_period(rate: u8) -> Duration {
    let rate = rate.clamp(MIN_REPEAT_RATE, MAX_REPEAT_RATE);
    Duration::from_secs_f64(0.5 / rate as f64)
}

impl RepeatEngine {
    pub const fn new() -> Self {
        RepeatEngine { slots: [None; NUM_KEYS] }
    }

    /// Starts repeating for analog key index `i`: presses immediately, so
    /// the first click has no added latency.
    pub fn start(&mut self, i: usize, button: Button, rate: u8, now: Instant) -> Edges {
        let mut edges = self.stop(i);
        let hp = half_period(rate);
        self.slots[i] = Some(Repeat { button, is_down: true, half_period: hp, next_toggle: now + hp });
        edges.push((button, false));
        edges
    }

    /// Stops repeating for key index `i`, releasing the button if it's
    /// currently in the down half of a click.
    pub fn stop(&mut self, i: usize) -> Edges {
        match self.slots[i].take() {
            Some(r) if r.is_down => vec![(r.button, true)],
            _ => Vec::new(),
        }
    }

    pub fn stop_all(&mut self) -> Edges {
        (0..NUM_KEYS).flat_map(|i| self.stop(i)).collect()
    }

    pub fn tick(&mut self, now: Instant) -> Edges {
        let mut edges = Vec::new();
        for r in self.slots.iter_mut().flatten() {
            if now < r.next_toggle {
                continue;
            }
            r.is_down = !r.is_down;
            edges.push((r.button, !r.is_down));
            r.next_toggle += r.half_period;
            // Fell more than a half period behind (thread stalled, system
            // busy): resync instead of firing a burst of catch-up clicks.
            if r.next_toggle <= now {
                r.next_toggle = now + r.half_period;
            }
        }
        edges
    }

    #[cfg(test)]
    fn is_active(&self, i: usize) -> bool {
        self.slots[i].is_some()
    }
}

static ENGINE: Mutex<RepeatEngine> = Mutex::new(RepeatEngine::new());

fn send_edges(edges: Edges) {
    for (button, up) in edges {
        send_button(button, up);
    }
}

pub fn repeat_start(i: usize, button: Button, rate: u8) {
    let edges = ENGINE.lock().unwrap().start(i, button, rate, Instant::now());
    send_edges(edges);
}

pub fn repeat_stop(i: usize) {
    let edges = ENGINE.lock().unwrap().stop(i);
    send_edges(edges);
}

pub fn repeat_stop_all() {
    let edges = ENGINE.lock().unwrap().stop_all();
    send_edges(edges);
}

/// Called every iteration of the driver's main loop.
pub fn repeat_tick() {
    let edges = ENGINE.lock().unwrap().tick(Instant::now());
    send_edges(edges);
}

#[cfg(test)]
mod tests {
    use super::*;

    const L: Button = Button::Left;

    #[test]
    fn classify_separates_mouse_values_from_keys() {
        assert_eq!(classify(VK_MOUSE_LEFT), Output::Mouse(Button::Left));
        assert_eq!(classify(VK_MOUSE_RIGHT), Output::Mouse(Button::Right));
        assert_eq!(classify(VK_MOUSE_LEFT_REPEAT), Output::MouseRepeat(Button::Left));
        assert_eq!(classify(VK_MOUSE_RIGHT_REPEAT), Output::MouseRepeat(Button::Right));
        assert_eq!(classify(VIRTUAL_KEY(0x41)), Output::Key(VIRTUAL_KEY(0x41)));
    }

    #[test]
    fn start_presses_immediately_and_stop_releases() {
        let mut e = RepeatEngine::new();
        let t0 = Instant::now();
        assert_eq!(e.start(3, L, 20, t0), vec![(L, false)]);
        assert!(e.is_active(3));
        assert_eq!(e.stop(3), vec![(L, true)]);
        assert!(!e.is_active(3));
        assert_eq!(e.stop(3), vec![]); // second stop is a no-op
    }

    #[test]
    fn twenty_per_second_toggles_every_25ms() {
        let mut e = RepeatEngine::new();
        let t0 = Instant::now();
        e.start(0, L, 20, t0);
        assert_eq!(e.tick(t0 + Duration::from_millis(24)), vec![]);
        assert_eq!(e.tick(t0 + Duration::from_millis(25)), vec![(L, true)]);
        assert_eq!(e.tick(t0 + Duration::from_millis(49)), vec![]);
        assert_eq!(e.tick(t0 + Duration::from_millis(50)), vec![(L, false)]);
        // Released while up: nothing left to release.
        assert_eq!(e.tick(t0 + Duration::from_millis(60)), vec![]);
    }

    #[test]
    fn one_second_of_ticks_gives_twenty_clicks() {
        let mut e = RepeatEngine::new();
        let t0 = Instant::now();
        let mut downs = e.start(0, L, 20, t0).iter().filter(|(_, up)| !up).count();
        // Simulate the main loop's ~0.5 ms cadence for just under 1 s.
        for step in 1..2000 {
            let edges = e.tick(t0 + Duration::from_micros(500 * step));
            downs += edges.iter().filter(|(_, up)| !up).count();
        }
        assert_eq!(downs, 20);
    }

    #[test]
    fn a_stall_does_not_cause_a_burst() {
        let mut e = RepeatEngine::new();
        let t0 = Instant::now();
        e.start(0, L, 20, t0);
        // 1 s with no ticks at all, then one tick: exactly one edge.
        assert_eq!(e.tick(t0 + Duration::from_secs(1)).len(), 1);
    }

    #[test]
    fn stop_all_releases_only_buttons_that_are_down() {
        let mut e = RepeatEngine::new();
        let t0 = Instant::now();
        e.start(0, L, 20, t0);
        e.start(1, Button::Right, 20, t0);
        e.tick(t0 + Duration::from_millis(25)); // both now up
        e.start(2, L, 20, t0 + Duration::from_millis(25)); // this one down
        assert_eq!(e.stop_all(), vec![(L, true)]);
    }

    #[test]
    fn rate_is_clamped() {
        assert_eq!(half_period(0), half_period(MIN_REPEAT_RATE));
        assert_eq!(half_period(255), half_period(MAX_REPEAT_RATE));
    }
}
