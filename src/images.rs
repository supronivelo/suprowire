//! Decode only the declared format. Both network boundaries use the same limits.
use crate::{Error, Result};
use std::io::Cursor;
use zune_core::{bytestream::ZCursor, options::DecoderOptions};

pub const MAX_BYTES: usize = 5 * 1024 * 1024;
const MAX_SIDE: usize = 8192;
const MAX_PIXELS: usize = 16_000_000;

fn dimensions(w: usize, h: usize) -> Result<()> {
    if w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE || w * h > MAX_PIXELS {
        return Err(Error::invalid("image dimensions"));
    }
    Ok(())
}

pub fn check(raw: &[u8], mime: &str) -> Result<()> {
    if raw.is_empty() || raw.len() > MAX_BYTES {
        return Err(Error::invalid("image size"));
    }
    let invalid = || Error::invalid("image data");
    match mime {
        "image/png" => {
            // Decode scanlines and verify the end of the stream without allocating
            // an entire (potentially 16-bit RGBA) screenshot.
            let mut options = png::DecodeOptions::default();
            options.set_ignore_checksums(false);
            options.set_skip_ancillary_crc_failures(false);
            options.set_ignore_text_chunk(true);
            options.set_ignore_iccp_chunk(true);
            let mut decoder = png::Decoder::new_with_options(Cursor::new(raw), options);
            let info = decoder.read_header_info().map_err(|_| invalid())?;
            dimensions(info.width as usize, info.height as usize)?;
            let mut reader = decoder.read_info().map_err(|_| invalid())?;
            if reader.info().animation_control.is_some() {
                return Err(invalid());
            }
            while reader.next_row().map_err(|_| invalid())?.is_some() {}
            reader.finish().map_err(|_| invalid())?;
        }
        "image/jpeg" => {
            let options = DecoderOptions::default()
                .set_max_width(MAX_SIDE)
                .set_max_height(MAX_SIDE)
                .set_strict_mode(true);
            let mut decoder = zune_jpeg::JpegDecoder::new_with_options(ZCursor::new(raw), options);
            decoder.decode_headers().map_err(|_| invalid())?;
            let (w, h) = decoder.dimensions().ok_or_else(invalid)?;
            dimensions(w, h)?;
            decoder.decode().map_err(|_| invalid())?;
        }
        "image/webp" => {
            let mut decoder =
                image_webp::WebPDecoder::new(Cursor::new(raw)).map_err(|_| invalid())?;
            let (w, h) = decoder.dimensions();
            dimensions(w as usize, h as usize)?;
            if decoder.is_animated() {
                return Err(invalid());
            }
            decoder.set_memory_limit(MAX_PIXELS * 4);
            let size = decoder.output_buffer_size().ok_or_else(invalid)?;
            decoder
                .read_image(&mut vec![0; size])
                .map_err(|_| invalid())?;
        }
        _ => return Err(Error::invalid("mime_type")),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{Engine, engine::general_purpose::STANDARD};

    fn padded_png(padding: usize) -> Vec<u8> {
        let mut bytes = Vec::new();
        let encoder = png::Encoder::new(&mut bytes, 1, 1);
        let mut writer = encoder.write_header().unwrap();
        writer
            .write_chunk(png::chunk::ChunkType(*b"vpAg"), &vec![0; padding])
            .unwrap();
        writer.write_image_data(&[0]).unwrap();
        writer.finish().unwrap();
        bytes
    }

    #[test]
    fn five_mib_is_inclusive_and_all_chunk_checksums_are_verified() {
        let mut raw = padded_png(MAX_BYTES - padded_png(0).len());
        assert_eq!(raw.len(), MAX_BYTES);
        check(&raw, "image/png").unwrap();
        raw.push(0);
        assert!(check(&raw, "image/png").is_err());
        raw.pop();
        raw[100] ^= 1;
        assert!(check(&raw, "image/png").is_err());
    }

    #[test]
    fn rejects_animation_even_when_the_first_frame_is_valid() {
        // Two one-pixel frames (red, blue) in each format.
        for (mime, encoded) in [
            (
                "image/png",
                concat!(
                    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAACGFjVEwAAAACAAAAAPONk3AAAAAa",
                    "ZmNUTAAAAAAAAAABAAAAAQAAAAAAAAAAAAAAAQAAa0r2gQAAAAxJREFUeJxj+M/AAAADAQEAyf6S",
                    "7wAAABpmY1RMAAAAAQAAAAEAAAABAAAAAAAAAAAAAAABAADwORxVAAAAEGZkQVQAAAACeJxjYGD4",
                    "DwABAwEAaL/t9AAAAABJRU5ErkJggg=="
                ),
            ),
            (
                "image/webp",
                concat!(
                    "UklGRoQAAABXRUJQVlA4WAoAAAACAAAAAAAAAAAAQU5JTQYAAAAAAAAAAABBTk1GKAAAAAAAAAAA",
                    "AAAAAAAAAAAAAAJWUDhMDwAAAC8AAAAABxD9j/4HIqL/AQBBTk1GKAAAAAAAAAAAAAAAAAAAAAAA",
                    "AABWUDhMDwAAAC8AAAAABxDR//4HIqL/AQA="
                ),
            ),
        ] {
            assert!(check(&STANDARD.decode(encoded).unwrap(), mime).is_err());
        }
    }

    #[test]
    fn dimensions_are_checked_before_multiplication_or_pixel_allocation() {
        assert!(dimensions(4000, 4000).is_ok());
        assert!(dimensions(4000, 4001).is_err());
        assert!(dimensions(1, 8192).is_ok());
        assert!(dimensions(usize::MAX, usize::MAX).is_err());
    }
}
