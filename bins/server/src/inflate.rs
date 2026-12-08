//! Compressed sockets (permessage-deflate, RFC 7692) for the exchange that
//! will not open one without them (Nado). The socket library knows no
//! extensions, so this sits between TLS and it: the HTTP answer passes as it
//! is, then each compressed message is inflated and handed on as a plain
//! frame. What we send goes uncompressed, which the extension allows. A socket
//! that asked for nothing passes through untouched.

use std::io;
use std::pin::Pin;
use std::task::{ready, Context, Poll};

use flate2::{Decompress, FlushDecompress, Status};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

/// What to ask for in the handshake: no parameters, so the exchange keeps its
/// window across messages and one inflater reads them all.
pub const OFFER: &str = "permessage-deflate";
/// A message inflated past this is refused; no exchange sends one near it.
const MOST: usize = 16 << 20;

pub struct Inflating<S> {
    inner: S,
    /// None where nothing was asked for: bytes pass as they come.
    deflate: Option<Box<Deflate>>,
}

impl<S> Inflating<S> {
    pub fn new(inner: S, deflate: bool) -> Self {
        Self { inner, deflate: deflate.then(Box::default) }
    }
}

struct Deflate {
    /// Still in the HTTP answer.
    handshake: bool,
    /// Read and not yet a whole frame.
    raw: Vec<u8>,
    /// Ready to hand on, from `sent`.
    out: Vec<u8>,
    sent: usize,
    inflater: Decompress,
    /// A compressed message split over frames: its opcode and payload so far.
    partial: Option<(u8, Vec<u8>)>,
    ended: bool,
}

impl Default for Deflate {
    fn default() -> Self {
        Self { handshake: true, raw: Vec::new(), out: Vec::new(), sent: 0, inflater: Decompress::new(false), partial: None, ended: false }
    }
}

/// One frame read whole: its first byte, payload unmasked, and its length in bytes.
struct Frame {
    first: u8,
    payload: Vec<u8>,
    size: usize,
}

fn invalid(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.to_string())
}

/// The first whole frame in `raw`, or none until more has come.
fn frame(raw: &[u8]) -> io::Result<Option<Frame>> {
    if raw.len() < 2 {
        return Ok(None);
    }
    let mut at = 2;
    let len = match raw[1] & 0x7f {
        126 if raw.len() >= 4 => {
            at = 4;
            u16::from_be_bytes([raw[2], raw[3]]) as usize
        }
        127 if raw.len() >= 10 => {
            at = 10;
            usize::try_from(u64::from_be_bytes(raw[2..10].try_into().map_err(|_| invalid("frame length"))?)).map_err(|_| invalid("frame too long"))?
        }
        126 | 127 => return Ok(None),
        n => n as usize,
    };
    if len > MOST {
        return Err(invalid("frame too long"));
    }
    let mask = if raw[1] & 0x80 != 0 {
        let Some(key) = raw.get(at..at + 4) else { return Ok(None) };
        at += 4;
        Some([key[0], key[1], key[2], key[3]])
    } else {
        None
    };
    let Some(body) = raw.get(at..at + len) else { return Ok(None) };
    let mut payload = body.to_vec();
    if let Some(key) = mask {
        payload.iter_mut().enumerate().for_each(|(i, b)| *b ^= key[i % 4]);
    }
    Ok(Some(Frame { first: raw[0], payload, size: at + len }))
}

/// A frame from the server's side: final, unmasked, no reserved bits.
fn plain(opcode: u8, payload: &[u8], into: &mut Vec<u8>) {
    into.push(0x80 | opcode);
    match payload.len() {
        n if n < 126 => into.push(n as u8),
        n if n <= 0xffff => {
            into.push(126);
            into.extend_from_slice(&(n as u16).to_be_bytes());
        }
        n => {
            into.push(127);
            into.extend_from_slice(&(n as u64).to_be_bytes());
        }
    }
    into.extend_from_slice(payload);
}

impl Deflate {
    /// Hands on the answer, then every whole frame read so far.
    fn process(&mut self) -> io::Result<()> {
        if self.handshake {
            let Some(end) = self.raw.windows(4).position(|w| w == b"\r\n\r\n") else { return Ok(()) };
            self.out.extend(self.raw.drain(..end + 4));
            self.handshake = false;
        }
        while let Some(f) = frame(&self.raw)? {
            let (fin, compressed, opcode) = (f.first & 0x80 != 0, f.first & 0x40 != 0, f.first & 0x0f);
            if compressed && matches!(opcode, 1 | 2) {
                if fin {
                    let data = self.inflate(f.payload)?;
                    plain(opcode, &data, &mut self.out);
                } else {
                    self.partial = Some((opcode, f.payload));
                }
            } else if opcode == 0 && self.partial.is_some() {
                let (first, mut so_far) = self.partial.take().unwrap_or_default();
                so_far.extend_from_slice(&f.payload);
                if so_far.len() > MOST {
                    return Err(invalid("message too long"));
                }
                if fin {
                    let data = self.inflate(so_far)?;
                    plain(first, &data, &mut self.out);
                } else {
                    self.partial = Some((first, so_far));
                }
            } else {
                self.out.extend_from_slice(&self.raw[..f.size]);
            }
            self.raw.drain(..f.size);
        }
        Ok(())
    }

    /// One message, the four bytes the sender left off put back.
    fn inflate(&mut self, mut data: Vec<u8>) -> io::Result<Vec<u8>> {
        data.extend_from_slice(&[0, 0, 0xff, 0xff]);
        let mut out = Vec::with_capacity(data.len() * 4);
        let mut used = 0;
        loop {
            if out.len() == out.capacity() {
                out.reserve(out.capacity().max(4096));
            }
            let (before_in, before_out) = (self.inflater.total_in(), out.len());
            let status = self.inflater.decompress_vec(&data[used..], &mut out, FlushDecompress::Sync).map_err(io::Error::other)?;
            used += (self.inflater.total_in() - before_in) as usize;
            if out.len() > MOST {
                return Err(invalid("message too long"));
            }
            let stuck = self.inflater.total_in() == before_in && out.len() == before_out;
            if status == Status::StreamEnd || (used >= data.len() && out.len() < out.capacity()) || (stuck && out.len() < out.capacity()) {
                return Ok(out);
            }
        }
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for Inflating<S> {
    fn poll_read(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let Some(d) = this.deflate.as_mut() else { return Pin::new(&mut this.inner).poll_read(cx, buf) };
        loop {
            if d.sent < d.out.len() {
                let n = (d.out.len() - d.sent).min(buf.remaining());
                buf.put_slice(&d.out[d.sent..d.sent + n]);
                d.sent += n;
                if d.sent == d.out.len() {
                    d.out.clear();
                    d.sent = 0;
                }
                return Poll::Ready(Ok(()));
            }
            if d.ended {
                return Poll::Ready(Ok(()));
            }
            let mut chunk = [0u8; 16 * 1024];
            let mut read = ReadBuf::new(&mut chunk);
            ready!(Pin::new(&mut this.inner).poll_read(cx, &mut read))?;
            if read.filled().is_empty() {
                d.ended = true;
                continue;
            }
            d.raw.extend_from_slice(read.filled());
            d.process()?;
        }
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Inflating<S> {
    fn poll_write(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.get_mut().inner).poll_write(cx, buf)
    }

    fn poll_write_vectored(self: Pin<&mut Self>, cx: &mut Context<'_>, bufs: &[io::IoSlice<'_>]) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.get_mut().inner).poll_write_vectored(cx, bufs)
    }

    fn is_write_vectored(&self) -> bool {
        self.inner.is_write_vectored()
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use flate2::write::DeflateEncoder;
    use flate2::Compression;

    use super::*;

    /// A message compressed as the extension sends it: raw deflate, synced, the tail cut.
    fn squeezed(encoder: &mut DeflateEncoder<Vec<u8>>, text: &str) -> Vec<u8> {
        encoder.write_all(text.as_bytes()).unwrap();
        encoder.flush().unwrap();
        let all = std::mem::take(encoder.get_mut());
        all[..all.len() - 4].to_vec()
    }

    fn compressed(first: u8, payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        plain(0, payload, &mut out);
        out[0] = first;
        out
    }

    #[test]
    fn compressed_messages_come_out_plain() {
        let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
        let one = squeezed(&mut encoder, r#"{"type":"trade","price":"1"}"#);
        // The second leans on the first's window, as the exchange's do.
        let two = squeezed(&mut encoder, r#"{"type":"trade","price":"2"}"#);
        let (half, rest) = two.split_at(two.len() / 2);

        let mut d = Deflate::default();
        d.raw.extend_from_slice(b"HTTP/1.1 101 Switching Protocols\r\nSec-WebSocket-Extensions: permessage-deflate\r\n\r\n");
        d.raw.extend(compressed(0xc1, &one));
        // A ping between, untouched; the second message over two frames.
        d.raw.extend([0x89, 0x00]);
        d.raw.extend(compressed(0x41, half));
        let tail = compressed(0x80, rest);
        d.raw.extend_from_slice(&tail[..3]);
        d.process().unwrap();
        d.raw.extend_from_slice(&tail[3..]);
        d.process().unwrap();

        let mut want = b"HTTP/1.1 101 Switching Protocols\r\nSec-WebSocket-Extensions: permessage-deflate\r\n\r\n".to_vec();
        plain(1, br#"{"type":"trade","price":"1"}"#, &mut want);
        want.extend([0x89, 0x00]);
        plain(1, br#"{"type":"trade","price":"2"}"#, &mut want);
        assert_eq!(d.out, want);
        assert!(d.raw.is_empty() && d.partial.is_none());
    }

    #[test]
    fn plain_frames_and_lengths_pass() {
        let long = "x".repeat(70_000);
        let mut d = Deflate { handshake: false, ..Deflate::default() };
        let mut frames = Vec::new();
        plain(1, b"hello", &mut frames);
        plain(1, long.as_bytes(), &mut frames);
        d.raw.extend_from_slice(&frames);
        d.process().unwrap();
        assert_eq!(d.out, frames);
    }
}
