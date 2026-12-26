//! Zero-dependency, pure-Rust RGBA8 PNG encoder (CRC-32 + uncompressed DEFLATE zlib blocks).

use std::fs;
use std::io;
use std::path::Path;

const PNG_SIGNATURE: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];
const MAX_DEFLATE_STORE_BLOCK: usize = 65_535;

/// Linear row-major RGBA8 pixel buffer ready for display or PNG export.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgbaFramebuffer {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl RgbaFramebuffer {
    pub fn new(width: u32, height: u32) -> Self {
        let len = (width as usize)
            .checked_mul(height as usize)
            .and_then(|px| px.checked_mul(4))
            .expect("framebuffer dimensions overflow");
        Self {
            width,
            height,
            pixels: vec![0; len],
        }
    }

    pub const fn width(&self) -> u32 {
        self.width
    }

    pub const fn height(&self) -> u32 {
        self.height
    }

    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    pub fn pixels_mut(&mut self) -> &mut [u8] {
        &mut self.pixels
    }

    #[inline]
    pub fn set_pixel(&mut self, x: u32, y: u32, rgba: [u8; 4]) {
        if x >= self.width || y >= self.height {
            return;
        }
        let idx = ((y as usize) * (self.width as usize) + (x as usize)) * 4;
        self.pixels[idx..idx + 4].copy_from_slice(&rgba);
    }

    #[inline]
    pub fn get_pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let idx = ((y as usize) * (self.width as usize) + (x as usize)) * 4;
        [
            self.pixels[idx],
            self.pixels[idx + 1],
            self.pixels[idx + 2],
            self.pixels[idx + 3],
        ]
    }

    /// Encodes this RGBA8 framebuffer into a standards-compliant PNG byte stream.
    pub fn encode_png(&self) -> Vec<u8> {
        let row_bytes = (self.width as usize) * 4;
        let raw_len = (row_bytes + 1) * (self.height as usize);
        let mut raw_scanlines = Vec::with_capacity(raw_len);
        for y in 0..self.height as usize {
            // PNG filter type 0 = None.
            raw_scanlines.push(0u8);
            let start = y * row_bytes;
            raw_scanlines.extend_from_slice(&self.pixels[start..start + row_bytes]);
        }

        let zlib_stream = encode_zlib_uncompressed(&raw_scanlines);

        let mut png = Vec::with_capacity(PNG_SIGNATURE.len() + 64 + zlib_stream.len());
        png.extend_from_slice(&PNG_SIGNATURE);

        // IHDR: width, height, bit_depth=8, color_type=6 (RGBA), compression=0, filter=0, interlace=0.
        let mut ihdr = [0u8; 13];
        ihdr[0..4].copy_from_slice(&self.width.to_be_bytes());
        ihdr[4..8].copy_from_slice(&self.height.to_be_bytes());
        ihdr[8] = 8;
        ihdr[9] = 6;
        ihdr[10] = 0;
        ihdr[11] = 0;
        ihdr[12] = 0;
        write_png_chunk(&mut png, *b"IHDR", &ihdr);
        write_png_chunk(&mut png, *b"IDAT", &zlib_stream);
        write_png_chunk(&mut png, *b"IEND", &[]);
        png
    }

    /// Encodes and writes the framebuffer to `path`, creating parent directories if needed.
    pub fn write_png(&self, path: &Path) -> io::Result<usize> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        let bytes = self.encode_png();
        fs::write(path, &bytes)?;
        Ok(bytes.len())
    }
}

fn write_png_chunk(out: &mut Vec<u8>, chunk_type: [u8; 4], data: &[u8]) {
    let len = u32::try_from(data.len()).expect("PNG chunk length fits in u32");
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(&chunk_type);
    out.extend_from_slice(data);

    let mut crc = 0xFFFF_FFFF_u32;
    crc = crc32_update(crc, &chunk_type);
    crc = crc32_update(crc, data);
    out.extend_from_slice(&(!crc).to_be_bytes());
}

fn encode_zlib_uncompressed(data: &[u8]) -> Vec<u8> {
    let block_count = data.len().div_ceil(MAX_DEFLATE_STORE_BLOCK).max(1);
    let mut out = Vec::with_capacity(2 + data.len() + block_count * 5 + 4);

    // Zlib header: CMF=0x78 (DEFLATE, 32K window), FLG=0x01 (FCHECK makes (CMF*256+FLG)%31 == 0).
    out.push(0x78);
    out.push(0x01);

    if data.is_empty() {
        out.push(0x01); // BFINAL=1, BTYPE=00 (stored)
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&(!0u16).to_le_bytes());
    } else {
        let mut offset = 0;
        while offset < data.len() {
            let remaining = data.len() - offset;
            let chunk_len = remaining.min(MAX_DEFLATE_STORE_BLOCK);
            let is_final = offset + chunk_len == data.len();

            out.push(if is_final { 0x01 } else { 0x00 });
            let len_u16 = chunk_len as u16;
            out.extend_from_slice(&len_u16.to_le_bytes());
            out.extend_from_slice(&(!len_u16).to_le_bytes());
            out.extend_from_slice(&data[offset..offset + chunk_len]);
            offset += chunk_len;
        }
    }

    let adler = adler32(data);
    out.extend_from_slice(&adler.to_be_bytes());
    out
}

fn crc32_update(mut crc: u32, bytes: &[u8]) -> u32 {
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            if (crc & 1) != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
        }
    }
    crc
}

#[cfg(test)]
fn crc32(bytes: &[u8]) -> u32 {
    !crc32_update(0xFFFF_FFFF, bytes)
}

fn adler32(bytes: &[u8]) -> u32 {
    const MOD_ADLER: u32 = 65_521;
    let mut s1: u32 = 1;
    let mut s2: u32 = 0;
    for &b in bytes {
        s1 = (s1 + u32::from(b)) % MOD_ADLER;
        s2 = (s2 + s1) % MOD_ADLER;
    }
    (s2 << 16) | s1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc32_and_adler32_match_known_test_vectors() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(adler32(b"Wikipedia"), 0x11E6_0398);
    }

    #[test]
    fn encodes_valid_png_chunks_and_checksums() {
        let mut fb = RgbaFramebuffer::new(4, 3);
        fb.set_pixel(0, 0, [0, 255, 255, 255]);
        fb.set_pixel(3, 2, [255, 0, 200, 255]);

        let bytes = fb.encode_png();
        assert_eq!(&bytes[0..8], &PNG_SIGNATURE);

        // Walk every chunk and verify CRC + IHDR/IDAT/IEND sequence.
        let mut cursor = 8;
        let mut chunk_names = Vec::new();
        while cursor < bytes.len() {
            let len = u32::from_be_bytes(bytes[cursor..cursor + 4].try_into().unwrap()) as usize;
            let name: [u8; 4] = bytes[cursor + 4..cursor + 8].try_into().unwrap();
            let payload = &bytes[cursor + 8..cursor + 8 + len];
            let stored_crc = u32::from_be_bytes(
                bytes[cursor + 8 + len..cursor + 12 + len]
                    .try_into()
                    .unwrap(),
            );
            let mut computed = 0xFFFF_FFFF_u32;
            computed = crc32_update(computed, &name);
            computed = crc32_update(computed, payload);
            assert_eq!(!computed, stored_crc, "CRC mismatch in chunk {name:?}");

            if &name == b"IHDR" {
                assert_eq!(u32::from_be_bytes(payload[0..4].try_into().unwrap()), 4);
                assert_eq!(u32::from_be_bytes(payload[4..8].try_into().unwrap()), 3);
                assert_eq!(payload[8], 8);
                assert_eq!(payload[9], 6);
            } else if &name == b"IDAT" {
                let header = u16::from_be_bytes([payload[0], payload[1]]);
                assert_eq!(header % 31, 0, "zlib header FCHECK must be divisible by 31");
            }

            chunk_names.push(name);
            cursor += 12 + len;
        }

        assert_eq!(chunk_names, vec![*b"IHDR", *b"IDAT", *b"IEND"]);
    }
}
