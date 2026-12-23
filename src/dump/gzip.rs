//! A gzip writer that can stop compressing.
//!
//! Attachments are mostly pictures, which are compressed already: running
//! them through deflate took nearly all of a backup's time and saved nothing.
//! Deflate has a block type for that, "stored", which copies bytes as they
//! are. This writer switches between the two inside one ordinary single-member
//! gzip stream, so every reader, older Lific versions included, sees a plain
//! `.tar.gz`.

use std::io::{self, Write};

use flate2::{Compress, Compression, Crc, FlushCompress};

/// The most a stored block can hold.
const MAX_STORED: usize = u16::MAX as usize;
/// How much of a file decides whether compressing it is worth the time.
pub(super) const SAMPLE_BYTES: usize = 16 * 1024;

pub(super) struct GzipWriter<W: Write> {
    inner: W,
    crc: Crc,
    deflate: Compress,
    /// Output of the last deflate call, or bytes waiting to fill a stored block.
    out: Vec<u8>,
    compressing: bool,
}

impl<W: Write> GzipWriter<W> {
    /// Start a gzip stream, compressing until told otherwise.
    pub(super) fn new(mut inner: W) -> io::Result<Self> {
        // Magic, deflate, no flags, no timestamp, no hint, unknown system.
        inner.write_all(&[0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 0xff])?;
        Ok(Self {
            inner,
            crc: Crc::new(),
            deflate: Compress::new(Compression::default(), false),
            out: Vec::with_capacity(MAX_STORED),
            compressing: true,
        })
    }

    /// Choose whether the bytes that follow are compressed.
    pub(super) fn set_compressing(&mut self, compressing: bool) -> io::Result<()> {
        if self.compressing && !compressing {
            // A sync flush ends on a byte boundary, where a stored block can
            // start. The reset forgets the window: the compressor counts only
            // its own bytes, so a match reaching back across stored blocks
            // would point at the wrong place.
            self.run_deflate(&[], FlushCompress::Sync)?;
            loop {
                let before = self.deflate.total_out();
                self.run_deflate(&[], FlushCompress::None)?;
                if self.deflate.total_out() == before {
                    break;
                }
            }
            self.deflate.reset();
            self.out.clear();
        } else if !self.compressing && compressing {
            self.write_stored(false)?;
        }
        self.compressing = compressing;
        Ok(())
    }

    /// Write the waiting bytes as one stored block.
    fn write_stored(&mut self, last: bool) -> io::Result<()> {
        if last || !self.out.is_empty() {
            let [low, high] = (self.out.len() as u16).to_le_bytes();
            self.inner
                .write_all(&[u8::from(last), low, high, !low, !high])?;
            self.inner.write_all(&self.out)?;
            self.out.clear();
        }
        Ok(())
    }

    /// End the stream and flush it. Nothing may be written afterwards.
    pub(super) fn finish(&mut self) -> io::Result<()> {
        self.set_compressing(false)?;
        self.write_stored(true)?;
        self.inner.write_all(&self.crc.sum().to_le_bytes())?;
        self.inner.write_all(&self.crc.amount().to_le_bytes())?;
        self.inner.flush()
    }

    fn run_deflate(&mut self, mut input: &[u8], flush: FlushCompress) -> io::Result<()> {
        loop {
            self.out.clear();
            let before = self.deflate.total_in();
            self.deflate
                .compress_vec(input, &mut self.out, flush)
                .map_err(io::Error::other)?;
            let taken = (self.deflate.total_in() - before) as usize;
            input = &input[taken..];
            self.inner.write_all(&self.out)?;
            if input.is_empty() {
                return Ok(());
            }
        }
    }
}

impl<W: Write> Write for GzipWriter<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let taken = if self.compressing {
            self.run_deflate(buf, FlushCompress::None)?;
            buf.len()
        } else {
            if self.out.len() == MAX_STORED {
                self.write_stored(false)?;
            }
            let len = buf.len().min(MAX_STORED - self.out.len());
            self.out.extend_from_slice(&buf[..len]);
            len
        };
        self.crc.update(&buf[..taken]);
        Ok(taken)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

/// Whether `sample` shrinks enough to be worth compressing the file it came
/// from: at least a tenth, which pictures, video and zips never do.
pub(super) fn worth_compressing(sample: &[u8]) -> bool {
    let limit = sample.len() - sample.len() / 10;
    let mut out = Vec::with_capacity(limit);
    // The output is capped at the limit, so reaching the end of the stream
    // inside it is the answer.
    matches!(
        Compress::new(Compression::fast(), false).compress_vec(
            sample,
            &mut out,
            FlushCompress::Finish
        ),
        Ok(flate2::Status::StreamEnd)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    fn noise(len: usize) -> Vec<u8> {
        use rand::RngCore;
        let mut bytes = vec![0; len];
        rand::thread_rng().fill_bytes(&mut bytes);
        bytes
    }

    #[test]
    fn mixed_streams_read_back_as_one_gzip_member() {
        let text = "the same words, over and over. ".repeat(9_000).into_bytes();
        let blob = noise(300_000);
        let mut expected = Vec::new();
        let mut gzip = GzipWriter::new(Vec::new()).unwrap();
        // The same text on both sides of the stored bytes: a compressor that
        // kept its window would refer back across them.
        for (compress, bytes) in [
            (true, &text),
            (false, &blob),
            (true, &text),
            (true, &blob),
            (false, &text),
            (false, &blob),
            (true, &text),
        ] {
            gzip.set_compressing(compress).unwrap();
            for chunk in bytes.chunks(70_001) {
                gzip.write_all(chunk).unwrap();
            }
            expected.extend_from_slice(bytes);
        }
        gzip.finish().unwrap();
        let packed = gzip.inner;
        assert!(packed.len() < expected.len() - 2 * text.len());

        // `GzDecoder` stops after the first member, as every released Lific does.
        let mut unpacked = Vec::new();
        let mut reader = flate2::bufread::GzDecoder::new(packed.as_slice());
        reader.read_to_end(&mut unpacked).unwrap();
        assert!(unpacked == expected, "the bytes changed on the way through");
        assert!(reader.into_inner().is_empty(), "nothing follows the member");
    }

    #[test]
    fn an_empty_stream_is_valid() {
        let mut gzip = GzipWriter::new(Vec::new()).unwrap();
        gzip.finish().unwrap();
        let packed = gzip.inner;
        let mut unpacked = Vec::new();
        flate2::read::GzDecoder::new(packed.as_slice())
            .read_to_end(&mut unpacked)
            .unwrap();
        assert!(unpacked.is_empty());
    }

    #[test]
    fn only_content_that_shrinks_is_worth_compressing() {
        assert!(worth_compressing(&b"level=info msg=ready ".repeat(700)));
        assert!(!worth_compressing(&noise(SAMPLE_BYTES)));
        assert!(!worth_compressing(&[]));
    }
}
