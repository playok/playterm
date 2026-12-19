//! Serial (COM port) sessions.

use std::time::Duration;

use anyhow::Context as _;
use playterm_i18n::{t, tr};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::mpsc;

use crate::keepalive::{IdleTimer, sleep_until};
use crate::session::{ConnectParams, EventSink, SessionCommand, SessionEvent};

pub use playterm_types::{SerialFlow, SerialParity, SerialSettings};

fn serial_builder(settings: &SerialSettings) -> anyhow::Result<tokio_serial::SerialPortBuilder> {
    use tokio_serial::{DataBits, FlowControl, Parity, StopBits};
    let data_bits = match settings.data_bits {
        5 => DataBits::Five,
        6 => DataBits::Six,
        7 => DataBits::Seven,
        8 => DataBits::Eight,
        n => anyhow::bail!(tr!("serial.data_bits_must_be_5_to_8", n = n)),
    };
    let stop_bits = match settings.stop_bits {
        1 => StopBits::One,
        2 => StopBits::Two,
        n => anyhow::bail!(tr!("serial.stop_bits_must_be_1_or_2", n = n)),
    };
    let parity = match settings.parity {
        SerialParity::None => Parity::None,
        SerialParity::Odd => Parity::Odd,
        SerialParity::Even => Parity::Even,
    };
    let flow = match settings.flow {
        SerialFlow::None => FlowControl::None,
        SerialFlow::Hardware => FlowControl::Hardware,
        SerialFlow::Software => FlowControl::Software,
    };
    Ok(tokio_serial::new(&settings.port, settings.baud).data_bits(data_bits).stop_bits(stop_bits).parity(parity).flow_control(flow))
}

/// A serial port present on this machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SerialPortEntry {
    pub name: String,
    /// Human readable device description, if known.
    pub description: String,
}

/// Lists the COM ports currently present.
pub fn list_ports() -> Vec<SerialPortEntry> {
    let mut ports: Vec<SerialPortEntry> = tokio_serial::available_ports()
        .unwrap_or_default()
        .into_iter()
        .map(|p| {
            let description = match p.port_type {
                tokio_serial::SerialPortType::UsbPort(usb) => usb.product.or(usb.manufacturer).unwrap_or_else(|| "USB".into()),
                tokio_serial::SerialPortType::BluetoothPort => "Bluetooth".into(),
                tokio_serial::SerialPortType::PciPort => "PCI".into(),
                tokio_serial::SerialPortType::Unknown => String::new(),
            };
            SerialPortEntry { name: p.port_name, description }
        })
        .collect();
    // COM2 before COM10.
    ports.sort_by_key(|p| {
        let digits: String = p.name.chars().filter(char::is_ascii_digit).collect();
        (digits.parse::<u32>().unwrap_or(u32::MAX), p.name.clone())
    });
    ports
}

/// The control side of a serial line: BREAK (used by consoles for ROMMON / password recovery)
/// and the DTR / RTS outputs.
pub(crate) trait SerialLine {
    /// Puts the line into the break state (`true`) or takes it out (`false`).
    fn set_break(&mut self, on: bool) -> std::io::Result<()>;
    fn set_dtr(&mut self, on: bool) -> std::io::Result<()>;
    fn set_rts(&mut self, on: bool) -> std::io::Result<()>;
}

impl SerialLine for tokio_serial::SerialStream {
    fn set_break(&mut self, on: bool) -> std::io::Result<()> {
        use tokio_serial::SerialPort as _;
        if on { tokio_serial::SerialPort::set_break(self) } else { self.clear_break() }.map_err(std::io::Error::other)
    }

    fn set_dtr(&mut self, on: bool) -> std::io::Result<()> {
        use tokio_serial::SerialPort as _;
        self.write_data_terminal_ready(on).map_err(std::io::Error::other)
    }

    fn set_rts(&mut self, on: bool) -> std::io::Result<()> {
        use tokio_serial::SerialPort as _;
        self.write_request_to_send(on).map_err(std::io::Error::other)
    }
}

/// Holds the line in the break state for `duration`. An adapter that cannot signal BREAK is
/// reported and the session goes on (#313); a line that cannot be taken out of the break state
/// again (after a second try) carries no data, so that ends the session.
async fn send_break<S: SerialLine>(stream: &mut S, duration: Duration, sink: &EventSink) -> anyhow::Result<()> {
    if let Err(e) = stream.set_break(true) {
        sink.notice(tr!("serial.cannot_send_break_e", e = e));
        return Ok(());
    }
    tokio::time::sleep(duration).await;
    if let Err(e) = stream.set_break(false) {
        log::warn!("ending BREAK failed, trying again: {e}");
        stream.set_break(false).context(t!("serial.the_line_is_stuck_in_the_break_state"))?;
    }
    sink.notice(t!("common.sent_break"));
    Ok(())
}

/// Sets DTR and RTS as asked. A driver that cannot (some USB adapters have no such pins) is
/// reported, not fatal: the line still carries data.
fn apply_signals<S: SerialLine>(stream: &mut S, dtr: Option<bool>, rts: Option<bool>, sink: &EventSink, report: bool) {
    for (name, level, result) in [("DTR", dtr, dtr.map(|on| stream.set_dtr(on))), ("RTS", rts, rts.map(|on| stream.set_rts(on)))] {
        match (level, result) {
            (Some(on), Some(Ok(()))) if report => {
                sink.notice(if on { tr!("serial.line_on", line = name) } else { tr!("serial.line_off", line = name) });
            }
            (_, Some(Err(e))) => sink.notice(tr!("serial.cannot_set_line", e = e, line = name)),
            _ => {}
        }
    }
}

pub(crate) async fn run(params: ConnectParams, commands: mpsc::UnboundedReceiver<SessionCommand>, sink: EventSink) -> anyhow::Result<()> {
    let settings = &params.serial;
    if settings.port.is_empty() {
        anyhow::bail!(t!("serial.choose_a_serial_port"));
    }
    let mut stream = {
        use tokio_serial::SerialPortBuilderExt as _;
        serial_builder(settings)?.open_native_async().with_context(|| tr!("common.cannot_open", arg0 = settings.port))?
    };
    sink.send(SessionEvent::Connected);
    apply_signals(&mut stream, Some(settings.dtr), settings.controls_rts().then_some(settings.rts), &sink, false);
    let idle = IdleTimer::new(&params.keepalive, false, &sink);
    serve(stream, commands, sink, idle, settings.break_duration()).await
}

/// Pumps bytes between the line and the session until closed.
pub(crate) async fn serve<S>(
    mut stream: S,
    mut commands: mpsc::UnboundedReceiver<SessionCommand>,
    sink: EventSink,
    mut idle: IdleTimer,
    break_duration: Duration,
) -> anyhow::Result<()>
where
    S: AsyncRead + AsyncWrite + SerialLine + Unpin,
{
    let mut buf = vec![0u8; 4096];
    loop {
        tokio::select! {
            n = stream.read(&mut buf) => {
                let n = n.context(t!("serial.receive_error_the_device_may_have_been_disconnected"))?;
                if n == 0 {
                    // Some drivers report an empty read on timeout; the line is still open.
                    tokio::time::sleep(Duration::from_millis(10)).await;
                    continue;
                }
                sink.data(buf[..n].to_vec()).await;
            }
            cmd = commands.recv() => match cmd {
                Some(SessionCommand::Input(data) | SessionCommand::Paste(data)) => {
                    stream.write_all(&data).await?;
                    idle.touch();
                }
                Some(SessionCommand::SendBreak) => send_break(&mut stream, break_duration, &sink).await?,
                Some(SessionCommand::SerialSignals { dtr, rts }) => apply_signals(&mut stream, dtr, rts, &sink, true),
                Some(SessionCommand::Resize { .. } | SessionCommand::Rdp(_)) => {}
                Some(SessionCommand::ShellDir) => sink.send(SessionEvent::ShellDir(None)),
                Some(SessionCommand::OpenSftp) => {
                    sink.send(SessionEvent::Sftp(Err(t!("serial.sftp_is_not_available_in_serial_sessions")
                    .into())));
                }
                Some(SessionCommand::Close) | None => return Ok(()),
            },
            _ = sleep_until(idle.deadline()) => {
                if let Some(text) = &idle.text {
                    stream.write_all(text).await?;
                }
                idle.touch();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use tokio::io::DuplexStream;

    use super::*;
    use crate::keepalive::{KeepAlive, KeepAliveMode};
    use crate::session::SessionHandle;

    /// What a [`FakeLine`] did, and failures to give (`"fail break"`, `"fail clear"`, `"fail rts"`).
    type Signals = Arc<std::sync::Mutex<Vec<String>>>;

    /// In-memory "serial line" that counts BREAK signals and records DTR / RTS.
    struct FakeLine {
        io: DuplexStream,
        breaks: Arc<AtomicUsize>,
        signals: Signals,
        /// When the line went into the break state.
        started: Option<tokio::time::Instant>,
    }

    impl FakeLine {
        fn new(io: DuplexStream) -> Self {
            Self { io, breaks: Arc::default(), signals: Arc::default(), started: None }
        }
    }

    impl AsyncRead for FakeLine {
        fn poll_read(
            mut self: std::pin::Pin<&mut Self>,
            cx: &mut std::task::Context<'_>,
            buf: &mut tokio::io::ReadBuf<'_>,
        ) -> std::task::Poll<std::io::Result<()>> {
            std::pin::Pin::new(&mut self.io).poll_read(cx, buf)
        }
    }

    impl AsyncWrite for FakeLine {
        fn poll_write(
            mut self: std::pin::Pin<&mut Self>,
            cx: &mut std::task::Context<'_>,
            buf: &[u8],
        ) -> std::task::Poll<std::io::Result<usize>> {
            std::pin::Pin::new(&mut self.io).poll_write(cx, buf)
        }
        fn poll_flush(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
            std::pin::Pin::new(&mut self.io).poll_flush(cx)
        }
        fn poll_shutdown(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
            std::pin::Pin::new(&mut self.io).poll_shutdown(cx)
        }
    }

    impl SerialLine for FakeLine {
        fn set_break(&mut self, on: bool) -> std::io::Result<()> {
            let mut signals = self.signals.lock().unwrap();
            let fail = if on { "fail break" } else { "fail clear" };
            if let Some(i) = signals.iter().position(|s| s == fail) {
                signals.remove(i);
                return Err(std::io::Error::other("not supported by this adapter"));
            }
            if on {
                self.breaks.fetch_add(1, Ordering::Relaxed);
                self.started = Some(tokio::time::Instant::now());
            } else if let Some(start) = self.started.take() {
                signals.push(format!("break {}ms", start.elapsed().as_millis()));
            }
            Ok(())
        }

        fn set_dtr(&mut self, on: bool) -> std::io::Result<()> {
            self.signals.lock().unwrap().push(format!("dtr {on}"));
            Ok(())
        }

        fn set_rts(&mut self, on: bool) -> std::io::Result<()> {
            if self.signals.lock().unwrap().iter().any(|s| s == "fail rts") {
                return Err(std::io::Error::other("no RTS pin"));
            }
            self.signals.lock().unwrap().push(format!("rts {on}"));
            Ok(())
        }
    }

    async fn next_event(h: &SessionHandle) -> SessionEvent {
        for _ in 0..500 {
            if let Some(e) = h.try_recv() {
                return e;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("timed out");
    }

    #[tokio::test(start_paused = true)]
    async fn types_keepalive_text_when_idle() {
        let (line, mut device) = tokio::io::duplex(1024);
        let (handle, commands, sink) = SessionHandle::new(Arc::new(|| {}));
        let keepalive = KeepAlive { mode: KeepAliveMode::Text, interval: 30, text: "\\x20\\b".into() };
        let idle = IdleTimer::new(&keepalive, false, &sink);
        let task = tokio::spawn(serve(FakeLine::new(line), commands, sink, idle, Duration::from_millis(300)));

        let mut buf = [0u8; 2];
        device.read_exact(&mut buf).await.unwrap();
        assert_eq!(&buf, b" \x08");
        let start = tokio::time::Instant::now();
        handle.send(b"x".to_vec());
        let mut buf = [0u8; 3];
        device.read_exact(&mut buf).await.unwrap();
        assert_eq!(&buf, b"x \x08", "the next one comes a full period after the input");
        assert!(start.elapsed() >= Duration::from_secs(30));

        handle.close();
        task.await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn pumps_data_and_breaks() {
        let (line, mut device) = tokio::io::duplex(1024);
        let breaks = Arc::new(AtomicUsize::new(0));
        let (handle, commands, sink) = SessionHandle::new(Arc::new(|| {}));
        let idle = IdleTimer::new(&KeepAlive::default(), false, &sink);
        let task = tokio::spawn(serve(
            FakeLine { breaks: breaks.clone(), ..FakeLine::new(line) },
            commands,
            sink,
            idle,
            Duration::from_millis(300),
        ));

        device.write_all(b"Router>").await.unwrap();
        assert!(matches!(next_event(&handle).await, SessionEvent::Data(d) if d == b"Router>"));

        handle.send(b"enable\r".to_vec());
        let mut buf = [0u8; 7];
        device.read_exact(&mut buf).await.unwrap();
        assert_eq!(&buf, b"enable\r");

        handle.send_break();
        assert!(matches!(next_event(&handle).await, SessionEvent::Notice(_)));
        assert_eq!(breaks.load(Ordering::Relaxed), 1);

        handle.close();
        task.await.unwrap().unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn sets_dtr_rts_and_holds_break_as_configured() {
        let (line, _device) = tokio::io::duplex(1024);
        let fake = FakeLine::new(line);
        let signals = fake.signals.clone();
        let (handle, commands, sink) = SessionHandle::new(Arc::new(|| {}));
        let idle = IdleTimer::new(&KeepAlive::default(), false, &sink);
        let task = tokio::spawn(serve(fake, commands, sink, idle, Duration::from_millis(1500)));

        handle.set_serial_signals(Some(false), None);
        assert!(matches!(next_event(&handle).await, SessionEvent::Notice(n) if n.contains("DTR")));
        handle.send_break();
        assert!(matches!(next_event(&handle).await, SessionEvent::Notice(_)));
        signals.lock().unwrap().push("fail rts".into());
        handle.set_serial_signals(None, Some(true));
        assert!(matches!(next_event(&handle).await, SessionEvent::Notice(n) if n.contains("RTS")), "a failure is told, not fatal");
        handle.send(b"x".to_vec());
        handle.close();
        task.await.unwrap().unwrap();
        assert_eq!(*signals.lock().unwrap(), ["dtr false", "break 1500ms", "fail rts"]);
    }

    /// A line on its own task, its far end, the session handle and the recorded signals.
    fn spawn_line() -> (tokio::task::JoinHandle<anyhow::Result<()>>, DuplexStream, SessionHandle, Signals) {
        let (line, device) = tokio::io::duplex(1024);
        let fake = FakeLine::new(line);
        let signals = fake.signals.clone();
        let (handle, commands, sink) = SessionHandle::new(Arc::new(|| {}));
        let idle = IdleTimer::new(&KeepAlive::default(), false, &sink);
        (tokio::spawn(serve(fake, commands, sink, idle, Duration::from_millis(300))), device, handle, signals)
    }

    #[tokio::test(start_paused = true)]
    async fn a_break_the_adapter_cannot_send_is_told_and_the_line_stays_open() {
        let (task, mut device, handle, signals) = spawn_line();
        signals.lock().unwrap().push("fail break".into());
        handle.send_break();
        match next_event(&handle).await {
            SessionEvent::Notice(n) => assert!(n.contains("not supported by this adapter"), "{n}"),
            other => panic!("expected a notice, got {other:?}"),
        }
        handle.send(b"show ver\r".to_vec());
        let mut buf = [0u8; 9];
        device.read_exact(&mut buf).await.unwrap();
        assert_eq!(&buf, b"show ver\r", "the session is still up");
        handle.close();
        task.await.unwrap().unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn ending_the_break_is_tried_again_before_giving_up() {
        let (task, _device, handle, signals) = spawn_line();
        signals.lock().unwrap().push("fail clear".into());
        handle.send_break();
        assert!(matches!(next_event(&handle).await, SessionEvent::Notice(_)));
        assert_eq!(signals.lock().unwrap().last().map(String::as_str), Some("break 300ms"), "the second try ended it");

        // A line that stays in the break state cannot carry data: the session ends, saying why.
        signals.lock().unwrap().extend(["fail clear".into(), "fail clear".into()]);
        handle.send_break();
        let err = task.await.unwrap().unwrap_err();
        assert!(format!("{err:#}").contains("not supported by this adapter"), "{err:#}");
    }

    #[test]
    fn settings_validation_and_summary() {
        let s = SerialSettings { port: "COM3".into(), baud: 115200, ..Default::default() };
        assert_eq!(s.line_summary(), "115200 8N1");
        assert!(serial_builder(&s).is_ok());
        assert!(serial_builder(&SerialSettings { data_bits: 9, ..s.clone() }).is_err());
        assert!(serial_builder(&SerialSettings { stop_bits: 3, ..s }).is_err());
    }
}
