//! A connection whose event queue does not fit the heap is closed, and every
//! other session keeps running (#643).
//!
//! One test, because the allocator below is global to this binary.
#![cfg(feature = "connector-session")]

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use aimdb_core::session::{
    serve, AuthError, BoxFut, CodecError, Connection, Dispatch, EnvelopeCodec, Inbound, Listener,
    Outbound, Payload, PeerInfo, RpcError, Session, SessionConfig, SessionCtx, TransportError,
    TransportResult,
};
use tokio::sync::mpsc;

/// Larger than anything a session allocates here except its event queue.
const LARGE: usize = 8 * 1024;

static HEAP_FULL: AtomicBool = AtomicBool::new(false);
static LARGE_REFUSED: AtomicUsize = AtomicUsize::new(0);
/// Sizes of the first large allocations granted since the last reset.
static GRANTED: [AtomicUsize; 3] = [const { AtomicUsize::new(0) }; 3];
static GRANTED_COUNT: AtomicUsize = AtomicUsize::new(0);

/// Refuses large allocations while [`HEAP_FULL`] is set, like a nearly full
/// embedded heap. A caller that cannot handle that aborts the test.
struct SmallHeap;

unsafe impl GlobalAlloc for SmallHeap {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if layout.size() >= LARGE {
            if HEAP_FULL.load(Ordering::SeqCst) {
                LARGE_REFUSED.fetch_add(1, Ordering::SeqCst);
                return core::ptr::null_mut();
            }
            let n = GRANTED_COUNT.fetch_add(1, Ordering::SeqCst);
            if let Some(size) = GRANTED.get(n) {
                size.store(layout.size(), Ordering::SeqCst);
            }
        }
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static HEAP: SmallHeap = SmallHeap;

struct ChannelListener(mpsc::UnboundedReceiver<ServerEnd>);
impl Listener for ChannelListener {
    fn accept(&mut self) -> BoxFut<'_, TransportResult<Box<dyn Connection>>> {
        Box::pin(async move {
            self.0
                .recv()
                .await
                .map(|end| Box::new(end) as Box<dyn Connection>)
                .ok_or(TransportError::Closed)
        })
    }
}

struct ServerEnd {
    rx: mpsc::UnboundedReceiver<Vec<u8>>,
    tx: mpsc::UnboundedSender<Vec<u8>>,
    peer: PeerInfo,
}
impl Connection for ServerEnd {
    fn recv(&mut self) -> BoxFut<'_, TransportResult<Option<Vec<u8>>>> {
        Box::pin(async move { Ok(self.rx.recv().await) })
    }
    fn send<'a>(&'a mut self, frame: &'a [u8]) -> BoxFut<'a, TransportResult<()>> {
        Box::pin(async move {
            self.tx
                .send(frame.to_vec())
                .map_err(|_| TransportError::Closed)
        })
    }
    fn peer(&self) -> &PeerInfo {
        &self.peer
    }
}

struct Client {
    tx: mpsc::UnboundedSender<Vec<u8>>,
    rx: mpsc::UnboundedReceiver<Vec<u8>>,
}
impl Client {
    fn connect(server: &mpsc::UnboundedSender<ServerEnd>) -> Self {
        let (tx, server_rx) = mpsc::unbounded_channel();
        let (server_tx, rx) = mpsc::unbounded_channel();
        let end = ServerEnd {
            rx: server_rx,
            tx: server_tx,
            peer: PeerInfo::default(),
        };
        assert!(server.send(end).is_ok(), "the server is running");
        Self { tx, rx }
    }

    /// The reply to one request, or `None` when the server closed the connection.
    async fn call(&mut self) -> Option<Vec<u8>> {
        let _ = self.tx.send(b"ping".to_vec());
        tokio::time::timeout(Duration::from_secs(5), self.rx.recv())
            .await
            .expect("the server neither answered nor closed the connection")
    }
}

struct PingCodec;
impl EnvelopeCodec for PingCodec {
    fn decode(&self, _: &[u8]) -> Result<Inbound, CodecError> {
        Ok(Inbound::Ping)
    }
    fn encode(&self, _: Outbound<'_>, out: &mut Vec<u8>) -> Result<(), CodecError> {
        out.extend_from_slice(b"pong");
        Ok(())
    }
    fn encode_inbound(&self, _: Inbound, _: &mut Vec<u8>) -> Result<(), CodecError> {
        Err(CodecError::Malformed)
    }
    fn decode_outbound<'a>(&self, _: &'a [u8]) -> Result<Outbound<'a>, CodecError> {
        Err(CodecError::Malformed)
    }
}

struct Idle;
impl Session for Idle {
    fn call<'a>(&'a mut self, _: &'a str, _: Payload) -> BoxFut<'a, Result<Payload, RpcError>> {
        Box::pin(async { Err(RpcError::NotFound) })
    }
    fn write<'a>(&'a mut self, _: &'a str, _: Payload) -> BoxFut<'a, Result<(), RpcError>> {
        Box::pin(async { Err(RpcError::NotFound) })
    }
}
impl Dispatch for Idle {
    fn authenticate<'a>(
        &'a self,
        _: &'a PeerInfo,
        _: Option<&'a [u8]>,
    ) -> BoxFut<'a, Result<SessionCtx, AuthError>> {
        Box::pin(async { Ok(SessionCtx::default()) })
    }
    fn open(&self, _: &SessionCtx) -> Box<dyn Session> {
        Box::new(Idle)
    }
}

#[tokio::test]
async fn a_connection_that_does_not_fit_the_heap_is_closed_alone() {
    let (connect, incoming) = mpsc::unbounded_channel();
    let server = tokio::spawn(serve(
        ChannelListener(incoming),
        Arc::new(PingCodec),
        Arc::new(Idle),
        SessionConfig::default(),
    ));

    GRANTED_COUNT.store(0, Ordering::SeqCst);
    let mut first = Client::connect(&connect);
    assert_eq!(first.call().await.as_deref(), Some(&b"pong"[..]));
    // The check must ask for exactly what the queue then takes; a smaller
    // request would pass on a heap the queue does not fit.
    let sizes: Vec<_> = GRANTED.iter().map(|s| s.load(Ordering::SeqCst)).collect();
    assert_eq!(GRANTED_COUNT.load(Ordering::SeqCst), 2, "check, then queue");
    assert_eq!(sizes[0], sizes[1]);

    HEAP_FULL.store(true, Ordering::SeqCst);
    let mut second = Client::connect(&connect);
    assert_eq!(second.call().await, None, "refused by closing it");
    assert!(LARGE_REFUSED.load(Ordering::SeqCst) > 0);
    assert_eq!(first.call().await.as_deref(), Some(&b"pong"[..]));

    // Memory is back: the server still accepts.
    HEAP_FULL.store(false, Ordering::SeqCst);
    let mut third = Client::connect(&connect);
    assert_eq!(third.call().await.as_deref(), Some(&b"pong"[..]));

    server.abort();
}
