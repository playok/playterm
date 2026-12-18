//! Paced pasting: sends pasted text a line or a byte at a time, for devices whose input
//! buffer overflows when a long configuration arrives at once (#249).

use std::collections::VecDeque;
use std::time::Duration;

use playterm_i18n::t;
use playterm_types::PasteDelay;
use tokio::sync::mpsc;
use tokio::time::Instant;

use crate::session::{EventSink, SessionCommand};

/// Puts a pacing task between the UI's commands and the connection when the site has a paste
/// delay; otherwise the connection reads the UI's commands as they are.
pub(crate) fn pace_commands(
    delay: PasteDelay,
    commands: mpsc::UnboundedReceiver<SessionCommand>,
    sink: &EventSink,
) -> mpsc::UnboundedReceiver<SessionCommand> {
    if delay.is_off() {
        return commands;
    }
    let (tx, rx) = mpsc::unbounded_channel();
    tokio::spawn(pace(delay.clamped(), commands, tx, sink.clone()));
    rx
}

/// Forwards every command at once, except pastes, which go out in [`PasteDelay::chunks`] with
/// their pauses. Typing goes through between the chunks; Ctrl+C drops what is left. Ends when
/// either side goes away: the UI dropping its handle closes the connection's command queue.
async fn pace(
    delay: PasteDelay,
    mut commands: mpsc::UnboundedReceiver<SessionCommand>,
    out: mpsc::UnboundedSender<SessionCommand>,
    sink: EventSink,
) {
    let mut queue: VecDeque<(Vec<u8>, Duration)> = VecDeque::new();
    let mut next = Instant::now();
    loop {
        tokio::select! {
            biased;
            cmd = commands.recv() => {
                let forward = match cmd {
                    None => return,
                    Some(SessionCommand::Paste(data)) => {
                        queue.extend(delay.chunks(&data));
                        continue;
                    }
                    Some(SessionCommand::Input(data)) => {
                        if data.contains(&0x03) && !queue.is_empty() {
                            queue.clear();
                            sink.notice(t!("paste.stopped_pasting_the_rest_was_not_sent"));
                        }
                        SessionCommand::Input(data)
                    }
                    Some(SessionCommand::Close) => {
                        queue.clear();
                        SessionCommand::Close
                    }
                    Some(other) => other,
                };
                if out.send(forward).is_err() {
                    return;
                }
            }
            () = tokio::time::sleep_until(next), if !queue.is_empty() => {
                let Some((bytes, pause)) = queue.pop_front() else { continue };
                if out.send(SessionCommand::Input(bytes)).is_err() {
                    return;
                }
                next = Instant::now() + pause;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::session::{SessionEvent, SessionHandle};

    fn input(cmd: Option<SessionCommand>) -> Vec<u8> {
        match cmd {
            Some(SessionCommand::Input(data)) => data,
            other => panic!("expected input, got {}", if other.is_some() { "another command" } else { "nothing" }),
        }
    }

    #[tokio::test(start_paused = true)]
    async fn sends_a_line_at_a_time() {
        let (handle, commands, sink) = SessionHandle::new(Arc::new(|| {}));
        let mut paced = pace_commands(PasteDelay { line_ms: 500, char_ms: 0 }, commands, &sink);
        let start = Instant::now();
        handle.paste(b"conf t\rhostname r1\rend\r".to_vec());
        assert_eq!(input(paced.recv().await), b"conf t\r");
        assert_eq!(input(paced.recv().await), b"hostname r1\r");
        assert!(start.elapsed() >= Duration::from_millis(500));
        assert_eq!(input(paced.recv().await), b"end\r");
        assert!(start.elapsed() >= Duration::from_millis(1000));
    }

    #[tokio::test(start_paused = true)]
    async fn typing_goes_between_chunks_and_ctrl_c_stops_the_paste() {
        let (handle, commands, sink) = SessionHandle::new(Arc::new(|| {}));
        let mut paced = pace_commands(PasteDelay { line_ms: 1000, char_ms: 0 }, commands, &sink);
        handle.paste(b"a\rb\rc\r".to_vec());
        assert_eq!(input(paced.recv().await), b"a\r");
        handle.send(b"x".to_vec());
        assert_eq!(input(paced.recv().await), b"x", "typing is not held back behind the paste");
        handle.send(vec![0x03]);
        assert_eq!(input(paced.recv().await), [0x03]);
        assert!(matches!(handle.try_recv(), Some(SessionEvent::Notice(_))));
        tokio::time::sleep(Duration::from_secs(5)).await;
        handle.send(b"y".to_vec());
        assert_eq!(input(paced.recv().await), b"y", "the rest of the paste was dropped");
    }

    #[tokio::test(start_paused = true)]
    async fn closes_when_the_ui_goes_away() {
        let (handle, commands, sink) = SessionHandle::new(Arc::new(|| {}));
        let mut paced = pace_commands(PasteDelay { line_ms: 0, char_ms: 10 }, commands, &sink);
        handle.paste(b"ab".to_vec());
        assert_eq!(input(paced.recv().await), b"a");
        drop(handle);
        drop(sink);
        // Whatever was already queued may still arrive; then the queue closes.
        while let Some(cmd) = paced.recv().await {
            assert!(matches!(cmd, SessionCommand::Input(_)));
        }
    }

    #[test]
    fn no_delay_needs_no_task() {
        // Outside a runtime: no task may be spawned when the site has no delay.
        let (handle, commands, sink) = SessionHandle::new(Arc::new(|| {}));
        let mut paced = pace_commands(PasteDelay::default(), commands, &sink);
        handle.paste(b"x\r".to_vec());
        assert!(matches!(paced.try_recv(), Ok(SessionCommand::Paste(d)) if d == b"x\r"));
    }
}
