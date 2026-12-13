//! Streaming readers shared by discovery, trimming and replay extraction.
use flate2::bufread::MultiGzDecoder;
use std::fs::File;
use std::io::{self, BufRead, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Compression {
    Gzip,
    Zstd,
}

impl Compression {
    pub fn from_path(path: &Path) -> Option<Self> {
        let ext = path.extension()?.to_str()?;
        if ext.eq_ignore_ascii_case("gz") {
            Some(Self::Gzip)
        } else if ext.eq_ignore_ascii_case("zst") {
            Some(Self::Zstd)
        } else {
            None
        }
    }

    pub fn copy_to(self, file: File, target: &mut File) -> io::Result<()> {
        let reader = BufReader::with_capacity(1024 * 1024, file);
        let mut writer = BufWriter::with_capacity(1024 * 1024, target);
        match self {
            Self::Gzip => io::copy(&mut MultiGzDecoder::new(reader), &mut writer)?,
            Self::Zstd => io::copy(&mut zstd::stream::Decoder::with_buffer(reader)?, &mut writer)?,
        };
        writer.flush()
    }

    pub fn read(self, mut file: File) -> io::Result<Vec<u8>> {
        // ISIZE covers only the final gzip member (modulo 2^32). The zstd
        // header describes only the first frame. Neither limits the stream.
        let mut output = Vec::new();
        match self {
            Self::Gzip => {
                let compressed = file.metadata()?.len();
                if compressed >= 18 {
                    file.seek(SeekFrom::End(-4))?;
                    let mut tail = [0; 4];
                    file.read_exact(&mut tail)?;
                    file.rewind()?;
                    let hint = u32::from_le_bytes(tail) as u64;
                    reserve_hint(&mut output, hint.min(compressed.saturating_mul(32)));
                }
                let reader = BufReader::with_capacity(1024 * 1024, file);
                MultiGzDecoder::new(reader).read_to_end(&mut output)?;
            }
            Self::Zstd => {
                let mut reader = BufReader::with_capacity(4 * 1024 * 1024, file);
                if let Ok(Some(size)) = zstd::zstd_safe::get_frame_content_size(reader.fill_buf()?) {
                    reserve_hint(&mut output, size);
                }
                zstd::stream::Decoder::with_buffer(reader)?.read_to_end(&mut output)?;
            }
        }
        Ok(output)
    }
}

fn reserve_hint(output: &mut Vec<u8>, size: u64) {
    // Cap speculative allocations from untrusted input. The extra byte lets
    // read_to_end probe EOF without doubling an exactly sized allocation.
    let _ = output.try_reserve_exact(size.min(512 * 1024 * 1024) as usize + 1);
}

pub fn read_compressed_demo(path: &Path) -> io::Result<Vec<u8>> {
    let format = Compression::from_path(path).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "expected a .gz or .zst demo"))?;
    format.read(File::open(path)?)
}
