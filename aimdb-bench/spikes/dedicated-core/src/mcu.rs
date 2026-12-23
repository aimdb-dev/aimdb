//! The emulated MCUs: one AimDB instance each, served by the real
//! `SerialServer` over a PTY. Tokio, not Embassy, and no UART bit timing.
use crate::{now, Cmd, Imu, MCUS, MCU_HZ};
use aimdb_core::{buffer::BufferCfg, remote::SecurityPolicy, AimDbBuilder, Name};
use aimdb_serial_connector::SerialServer;
use aimdb_tokio_adapter::{net::TokioByteStream, TokioAdapter, TokioRecordRegistrarExt};
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio_serial::{SerialPort, SerialStream};

/// Counts the bytes the board writes.
struct Counted(SerialStream, Arc<AtomicU64>);
impl AsyncRead for Counted {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        b: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.0).poll_read(cx, b)
    }
}
impl AsyncWrite for Counted {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        b: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        let r = Pin::new(&mut self.0).poll_write(cx, b);
        if let Poll::Ready(Ok(n)) = r {
            self.1.fetch_add(n as u64, Relaxed);
        }
        r
    }
    // A PTY has no UART to drain: tcdrain would wait for the peer's read.
    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Ok(()))
    }
    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

pub fn run() {
    unsafe { libc::prctl(libc::PR_SET_TIMERSLACK, 1) };
    let rtt = Arc::new(Mutex::new(Vec::<(u64, u64)>::with_capacity(1 << 16)));
    let sent = Arc::new(Mutex::new(Vec::<u64>::with_capacity(1 << 16)));
    let bytes = Arc::new(AtomicU64::new(0));
    let (rtt2, sent2, bytes2) = (rtt.clone(), sent.clone(), bytes.clone());
    std::thread::spawn(move || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async move {
                let mut keep = vec![];
                for id in 0..MCUS {
                    let (board, line) = SerialStream::pair().unwrap();
                    println!("{}", line.name().unwrap());
                    keep.push(line);
                    let (rtt, sent, bytes) = (
                        rtt2.clone(),
                        sent2.clone(),
                        if id == 0 {
                            bytes2.clone()
                        } else {
                            Default::default()
                        },
                    );
                    tokio::spawn(async move {
                        let mut policy = SecurityPolicy::read_write();
                        policy.allow_write_key("cmd");
                        let mut b = AimDbBuilder::new()
                            .runtime(Arc::new(TokioAdapter))
                            .with_connector(
                                SerialServer::new(TokioByteStream(Counted(board, bytes)))
                                    .security_policy(policy),
                            );
                        b.configure(Name::<Imu>::new("imu"), |r| {
                            r.buffer(BufferCfg::SpmcRing { capacity: 64 })
                                .with_remote_access()
                                .source(move |_, p| async move {
                                    // Spread the boards over the period.
                                    tokio::time::sleep(Duration::from_micros(500 * id as u64))
                                        .await;
                                    let mut tick = tokio::time::interval(Duration::from_micros(
                                        1_000_000 / MCU_HZ,
                                    ));
                                    for seq in 0..=u32::MAX {
                                        tick.tick().await;
                                        let t = now();
                                        if id == 0 {
                                            sent.lock().unwrap().push(t)
                                        }
                                        p.produce(Imu {
                                            t,
                                            seq,
                                            accel: [0.01, -0.02, 9.81],
                                            gyro: [seq as f32 * 0.001, 0.5, -0.25],
                                        });
                                    }
                                });
                        });
                        b.configure(Name::<Cmd>::new("cmd"), |r| {
                            r.buffer(BufferCfg::SpmcRing { capacity: 64 })
                                .with_remote_access()
                                .tap(move |_, mut rd| async move {
                                    while let Ok(c) = rd.recv().await {
                                        rtt.lock()
                                            .unwrap()
                                            .push((c.value.t, now().saturating_sub(c.value.t)))
                                    }
                                });
                        });
                        b.run().await.unwrap();
                    });
                }
                std::future::pending::<()>().await;
            })
    });
    // The host closes stdin when its run is over.
    let _ = std::io::read_to_string(std::io::stdin());
    let sent = sent.lock().unwrap();
    let mut out = format!(
        "wire {} -\n",
        bytes.load(Relaxed) / (sent.len() as u64).max(1)
    );
    for t in sent.iter() {
        out += &format!("sent {t} -\n")
    }
    for (t, d) in rtt.lock().unwrap().iter() {
        out += &format!("rtt {t} {d}\n")
    }
    print!("{out}");
}
