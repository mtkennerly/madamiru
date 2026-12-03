use crate::path::StrictPath;

use super::Error;

pub fn load(source: &StrictPath) -> Result<iced::widget::image::Handle, Error> {
    let bytes = source.try_read_bytes()?;

    match infer::get(&bytes).map(|kind| kind.mime_type()) {
        Some("image/avif") => return decode_avif(&bytes),
        Some("image/jxl") => return decode_jxl(&bytes),
        _ => {}
    }

    if source
        .file_extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("tga"))
        && image::guess_format(&bytes).is_err()
    {
        return decode_tga(&bytes);
    }

    Ok(iced::widget::image::Handle::from_bytes(bytes))
}

fn unpremultiply_rgba8(rgba: &mut [u8]) {
    for px in rgba.as_chunks_mut::<4>().0 {
        let a = px[3];
        if a == 0 {
            px[..3].fill(0);
        } else if a < 255 {
            let a16 = u16::from(a);
            for c in &mut px[..3] {
                *c = ((u16::from(*c) * 255 + a16 / 2) / a16).min(255) as u8;
            }
        }
    }
}

fn decode_avif(bytes: &[u8]) -> Result<iced::widget::image::Handle, Error> {
    let image = av1oxide::avif::decode(bytes).map_err(|e| Error::Image(e.to_string()))?;
    let mut rgba = image.to_rgba8().map_err(|e| Error::Image(e.to_string()))?;
    if image.premultiplied_alpha() {
        unpremultiply_rgba8(&mut rgba.pixels);
    }
    Ok(iced::widget::image::Handle::from_rgba(
        rgba.width,
        rgba.height,
        rgba.pixels,
    ))
}

fn decode_jxl(bytes: &[u8]) -> Result<iced::widget::image::Handle, Error> {
    let mut decoder = jxl_oxide::JxlImage::builder()
        .read(std::io::Cursor::new(bytes))
        .map_err(|e| Error::Image(e.to_string()))?;

    let alpha_associated = decoder
        .image_header()
        .metadata
        .ec_info
        .iter()
        .find_map(|ec| ec.alpha_associated())
        .unwrap_or(false);

    decoder.request_color_encoding(jxl_oxide::EnumColourEncoding::srgb(
        jxl_oxide::RenderingIntent::Relative,
    ));

    let render = decoder.render_frame(0).map_err(|e| Error::Image(e.to_string()))?;
    let mut stream = render.stream();
    let width = stream.width();
    let height = stream.height();
    let channels = stream.channels() as usize;
    let (raw_len, rgba_len) = (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| Some((pixels.checked_mul(channels)?, pixels.checked_mul(4)?)))
        .ok_or_else(|| Error::Image("Image dimensions overflow".to_string()))?;

    let mut raw = vec![0; raw_len];
    stream.write_to_buffer(&mut raw);

    let mut rgba = match channels {
        4 => raw,
        3 => {
            let mut rgba = Vec::with_capacity(rgba_len);
            for &[r, g, b] in raw.as_chunks::<3>().0 {
                rgba.extend_from_slice(&[r, g, b, 255]);
            }
            rgba
        }
        2 => {
            let mut rgba = Vec::with_capacity(rgba_len);
            for &[y, a] in raw.as_chunks::<2>().0 {
                rgba.extend_from_slice(&[y, y, y, a]);
            }
            rgba
        }
        1 => {
            let mut rgba = Vec::with_capacity(rgba_len);
            for &y in &raw {
                rgba.extend_from_slice(&[y, y, y, 255]);
            }
            rgba
        }
        _ => return Err(Error::Image(format!("Unsupported JXL channel count: {channels}"))),
    };

    if alpha_associated {
        unpremultiply_rgba8(&mut rgba);
    }

    Ok(iced::widget::image::Handle::from_rgba(width, height, rgba))
}

fn decode_tga(bytes: &[u8]) -> Result<iced::widget::image::Handle, Error> {
    let image = image::load_from_memory_with_format(bytes, image::ImageFormat::Tga)
        .map_err(|e| Error::Image(e.to_string()))?
        .into_rgba8();
    let (width, height) = image.dimensions();
    Ok(iced::widget::image::Handle::from_rgba(width, height, image.into_raw()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_static_avif_jxl_and_tga() {
        let avif = [
            0x00, 0x00, 0x00, 0x20, 0x66, 0x74, 0x79, 0x70, 0x61, 0x76, 0x69, 0x66, 0x00, 0x00, 0x00, 0x00, 0x61, 0x76,
            0x69, 0x66, 0x6d, 0x69, 0x66, 0x31, 0x6d, 0x69, 0x61, 0x66, 0x4d, 0x41, 0x31, 0x41, 0x00, 0x00, 0x00, 0xf2,
            0x6d, 0x65, 0x74, 0x61, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x28, 0x68, 0x64, 0x6c, 0x72, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x70, 0x69, 0x63, 0x74, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x6c, 0x69, 0x62, 0x61, 0x76, 0x69, 0x66, 0x00, 0x00, 0x00, 0x00, 0x0e, 0x70, 0x69,
            0x74, 0x6d, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x1e, 0x69, 0x6c, 0x6f, 0x63, 0x00, 0x00,
            0x00, 0x00, 0x44, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x01, 0x1a, 0x00, 0x00,
            0x00, 0x17, 0x00, 0x00, 0x00, 0x28, 0x69, 0x69, 0x6e, 0x66, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00,
            0x00, 0x1a, 0x69, 0x6e, 0x66, 0x65, 0x02, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x61, 0x76, 0x30, 0x31,
            0x43, 0x6f, 0x6c, 0x6f, 0x72, 0x00, 0x00, 0x00, 0x00, 0x6a, 0x69, 0x70, 0x72, 0x70, 0x00, 0x00, 0x00, 0x4b,
            0x69, 0x70, 0x63, 0x6f, 0x00, 0x00, 0x00, 0x14, 0x69, 0x73, 0x70, 0x65, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x10, 0x70, 0x69, 0x78, 0x69, 0x00, 0x00, 0x00, 0x00,
            0x03, 0x08, 0x08, 0x08, 0x00, 0x00, 0x00, 0x0c, 0x61, 0x76, 0x31, 0x43, 0x81, 0x20, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x13, 0x63, 0x6f, 0x6c, 0x72, 0x6e, 0x63, 0x6c, 0x78, 0x00, 0x01, 0x00, 0x0d, 0x00, 0x06, 0x80, 0x00,
            0x00, 0x00, 0x17, 0x69, 0x70, 0x6d, 0x61, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x01, 0x04,
            0x01, 0x02, 0x83, 0x04, 0x00, 0x00, 0x00, 0x1f, 0x6d, 0x64, 0x61, 0x74, 0x12, 0x00, 0x0a, 0x07, 0x38, 0x00,
            0x06, 0x10, 0x10, 0xd0, 0x69, 0x32, 0x0a, 0x1f, 0xf0, 0x3f, 0xff, 0xff, 0xc4, 0x00, 0x00, 0xaf, 0x70,
        ];
        assert!(matches!(
            decode_avif(&avif),
            Ok(iced::widget::image::Handle::Rgba {
                width: 1,
                height: 1,
                ..
            })
        ));

        let jxl = [
            0xff, 0x0a, 0x30, 0x54, 0x10, 0x09, 0x08, 0x06, 0x01, 0x00, 0x78, 0x00, 0x4b, 0x38, 0x41, 0x3c, 0xb6, 0x3a,
            0x51, 0xfe, 0x00, 0x47, 0x1e, 0xa0, 0x85, 0xb8, 0x27, 0x1a, 0x48, 0x45, 0x84, 0x1b, 0x71, 0x4f, 0xa8, 0x3e,
            0x8e, 0x30, 0x03, 0x92, 0x84, 0x01,
        ];
        match decode_jxl(&jxl).unwrap() {
            iced::widget::image::Handle::Rgba {
                width, height, pixels, ..
            } => {
                assert!(width > 0 && height > 0);
                assert_eq!(pixels.len(), (width * height * 4) as usize);
            }
            other => panic!("expected RGBA handle for JXL, got {other:?}"),
        }

        let mut tga = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgba8(2, 2)
            .write_to(&mut tga, image::ImageFormat::Tga)
            .unwrap();
        assert!(matches!(
            decode_tga(&tga.into_inner()),
            Ok(iced::widget::image::Handle::Rgba {
                width: 2,
                height: 2,
                ..
            })
        ));
    }
}
