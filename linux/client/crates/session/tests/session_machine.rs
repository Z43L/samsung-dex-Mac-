//! Headless tests of the Wi-Fi-first state machine with a scripted
//! fake link/connector: pong loss, degradation, adaptive profile and
//! full reconnection. The clock is injected, so RTTs are exact.

use core_protocol::{
    encode_command, DisplayProfile, Frame, Handshake, Telemetry, CH_AUDIO, CH_CONTROL, CH_VIDEO, CMD_PONG,
    CODEC_HEVC, FLAG_HEVC, FLAG_KEYFRAME, FLAG_URGENT, PRESETS,
};
use session::{
    Connector, Event, Link, Session, SessionError, State, PING_INTERVAL, PONG_TIMEOUT,
};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

type Result<T> = session::Result<T>;

struct FakeLink {
    inbox: Vec<Frame>,
    fail_poll: bool,
    one_per_poll: bool,
}

impl Link for FakeLink {
    fn poll(&mut self) -> Result<Vec<Frame>> {
        if self.fail_poll {
            return Err(SessionError::Other("wifi drop".into()));
        }
        if self.one_per_poll && !self.inbox.is_empty() {
            return Ok(vec![self.inbox.remove(0)]);
        }
        Ok(std::mem::take(&mut self.inbox))
    }
    fn send_control(&mut self, _payload: &[u8]) -> Result<()> {
        Ok(())
    }
    fn send_input(&mut self, _payload: &[u8]) -> Result<()> {
        Ok(())
    }
    fn close(&mut self) {}
}

/// Scripted connector: `script` says per establish() whether it fails;
/// successful establishes hand out queued links (or a fresh idle link).
struct FakeConnector {
    script: VecDeque<bool>, // true = succeed
    links: VecDeque<FakeLink>,
    established_profiles: Vec<usize>,
}

impl FakeConnector {
    fn new(script: Vec<bool>) -> Self {
        FakeConnector { script: script.into(), links: VecDeque::new(), established_profiles: Vec::new() }
    }
}

impl Connector for FakeConnector {
    fn establish(&mut self, profile: &DisplayProfile) -> Result<(Box<dyn Link>, Handshake)> {
        let ok = self.script.pop_front().unwrap_or(true);
        if !ok {
            return Err(SessionError::Other("phone not found".into()));
        }
        self.established_profiles.push(
            PRESETS.iter().position(|p| p.id == profile.id).unwrap_or(usize::MAX),
        );
        let link = self
            .links
            .pop_front()
            .unwrap_or(FakeLink { inbox: vec![], fail_poll: false, one_per_poll: false });
        Ok((
            Box::new(link),
            Handshake {
                version: 1,
                codec: CODEC_HEVC,
                display_id: 7,
                width: 1920,
                height: 1080,
                dpi: 160,
                device_name: "samsung SM-S918B".into(),
            },
        ))
    }
}

fn pong() -> Frame {
    Frame::new(CH_CONTROL, FLAG_URGENT, 0, encode_command(CMD_PONG))
}

fn session(script: Vec<bool>) -> Session<FakeConnector> {
    Session::new(FakeConnector::new(script), 2) // base profile idx 2
}


fn preloaded_session(pongs: usize, script: Vec<bool>) -> Session<FakeConnector> {
    let mut c = FakeConnector::new(script);
    let mut link = FakeLink { inbox: vec![], fail_poll: false, one_per_poll: false };
    for _ in 0..pongs {
        link.inbox.push(pong());
    }
    c.links.push_back(link);
    Session::new(c, 2)
}


fn paced_session(pongs: usize) -> Session<FakeConnector> {
    let mut c = FakeConnector::new(vec![true]);
    let mut link = FakeLink { inbox: vec![], fail_poll: false, one_per_poll: true };
    for _ in 0..pongs {
        link.inbox.push(pong());
    }
    c.links.push_back(link);
    Session::new(c, 2)
}

/// One ping/pong round trip with an exact RTT: tick at `t`, then tick
/// at `t + rtt` (the pong is polled then). Two pongs are consumed per
/// round trip due to poll-before-ping ordering; preload accordingly.
/// Returns the time of the pong tick.
fn roundtrip(s: &mut Session<FakeConnector>, t: Instant, rtt: Duration) -> Instant {
    s.tick(t);
    let pong_at = t + rtt;
    s.tick(pong_at);
    pong_at
}

#[test]
fn connect_handshake_and_events() {
    let mut s = session(vec![true]);
    let t0 = Instant::now();
    s.start(t0);
    assert_eq!(s.state(), State::Connected);
    let events = s.drain_events();
    assert!(events.iter().any(|e| matches!(e, Event::Handshake(_))));
    assert!(events.iter().any(|e| matches!(e, Event::StateChanged(State::Connected))));
}

#[test]
fn pong_timeout_triggers_reconnect_with_backoff() {
    let mut s = session(vec![true, true]);
    let t0 = Instant::now();
    s.start(t0);
    s.drain_events();
    s.tick(t0 + PONG_TIMEOUT + Duration::from_millis(100));
    assert_eq!(s.state(), State::Reconnecting);
    let events = s.drain_events();
    assert!(events.iter().any(|e| matches!(
        e,
        Event::ReconnectScheduled { attempt: 1, delay: d } if *d == Duration::from_secs(1)
    )));
    s.tick(t0 + PONG_TIMEOUT + Duration::from_millis(500));
    assert_eq!(s.state(), State::Reconnecting);
    s.tick(t0 + PONG_TIMEOUT + Duration::from_millis(1200));
    assert_eq!(s.state(), State::Connected);
}

#[test]
fn failed_reconnect_escalates_backoff() {
    let mut s = session(vec![true, false, true]);
    let t0 = Instant::now();
    s.start(t0);
    s.drain_events();
    s.tick(t0 + PONG_TIMEOUT + Duration::from_millis(100)); // -> Reconnecting, 1 s
    s.tick(t0 + PONG_TIMEOUT + Duration::from_millis(1200)); // establish fails -> attempt 2, 2 s
    let events = s.drain_events();
    assert!(events.iter().any(|e| matches!(
        e,
        Event::ReconnectScheduled { attempt: 2, delay: d } if *d == Duration::from_secs(2)
    )));
    assert_eq!(s.state(), State::Reconnecting);
    s.tick(t0 + PONG_TIMEOUT + Duration::from_millis(3400)); // 2 s later: succeeds
    assert_eq!(s.state(), State::Connected);
}

#[test]
fn link_error_triggers_reconnect() {
    let mut c = FakeConnector::new(vec![true, true]);
    c.links.push_back(FakeLink { inbox: vec![], fail_poll: true, one_per_poll: false });
    let mut s = Session::new(c, 2);
    let t0 = Instant::now();
    s.start(t0);
    s.tick(t0 + Duration::from_millis(50));
    assert_eq!(s.state(), State::Reconnecting);
}

#[test]
fn telemetry_and_video_frames_flow() {
    let mut c = FakeConnector::new(vec![true]);
    let t = Telemetry { battery: 88, charging: false, fps: 60.0, bitrate_kbps: 14000 };
    c.links.push_back(FakeLink {
        inbox: vec![
            Frame::new(CH_CONTROL, 0, 0, t.encode_payload()),
            Frame::new(CH_VIDEO, FLAG_HEVC | FLAG_KEYFRAME, 0, vec![1, 2, 3]),
            Frame::new(CH_AUDIO, 0, 0, vec![0; 16]),
        ],
        fail_poll: false,
        one_per_poll: false,
    });
    let mut s = Session::new(c, 2);
    let t0 = Instant::now();
    s.start(t0);
    s.drain_events();
    s.tick(t0 + Duration::from_millis(50));
    let events = s.drain_events();
    assert!(events.iter().any(|e| matches!(e, Event::Telemetry(tm) if tm.battery == 88)));
    assert!(events.iter().any(|e| matches!(e, Event::VideoFrame(_))));
    assert!(events.iter().any(|e| matches!(e, Event::AudioFrame(_))));
}

#[test]
fn sustained_high_rtt_degrades_and_steps_profile_down() {
    let mut s = paced_session(6);
    let t0 = Instant::now();
    s.start(t0);
    s.drain_events();
    // 3 round trips at 120 ms RTT (> 80 ms threshold).
    let mut t = t0 + PING_INTERVAL + Duration::from_millis(1);
    for _ in 0..3 {
        t = roundtrip(&mut s, t, Duration::from_millis(120)) + PING_INTERVAL;
    }
    assert_eq!(s.state(), State::Degraded);
    assert_eq!(s.profile_idx, 1); // stepped down from base 2
    let events = s.drain_events();
    assert!(events.iter().any(|e| matches!(e, Event::ProfileChanged(1))));
    assert!(events.iter().any(|e| matches!(e, Event::Rtt(r) if *r > 80.0)));
}

#[test]
fn degraded_recovers_after_30s_of_good_rtt() {
    let mut s = paced_session(40);
    let t0 = Instant::now();
    s.start(t0);
    let mut t = t0 + PING_INTERVAL + Duration::from_millis(1);
    for _ in 0..3 {
        t = roundtrip(&mut s, t, Duration::from_millis(120)) + PING_INTERVAL;
    }
    assert_eq!(s.state(), State::Degraded);
    s.drain_events();
    // Good RTTs (20 ms) sustained: after >=30 s of streak the session
    // recovers and the profile steps back up.
    let streak_start = t;
    while t.duration_since(streak_start) < Duration::from_secs(31) {
        t = roundtrip(&mut s, t, Duration::from_millis(20)) + PING_INTERVAL;
    }
    // One extra tick to let the recovery check run.
    s.tick(t);
    assert_eq!(s.state(), State::Connected);
    assert_eq!(s.profile_idx, 2);
}
