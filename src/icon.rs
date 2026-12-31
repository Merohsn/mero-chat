//! The app icon: his own artwork, embedded at every size and never redrawn.
//!
//! `assets/icon/<n>.png` are single downsamples of his 2048 px original, made with the white page
//! flood filled away from the corners so the rounded square fills the icon. `glyph-<n>.png` is the
//! white silhouette of the bubble and the M: the one place a monochrome mark belongs, the small
//! notification-area icon, as with his other apps.

const ART: &[(u32, &[u8])] = &[
    (16, include_bytes!("../assets/icon/16.png")),
    (20, include_bytes!("../assets/icon/20.png")),
    (24, include_bytes!("../assets/icon/24.png")),
    (32, include_bytes!("../assets/icon/32.png")),
    (40, include_bytes!("../assets/icon/40.png")),
    (48, include_bytes!("../assets/icon/48.png")),
    (64, include_bytes!("../assets/icon/64.png")),
    (128, include_bytes!("../assets/icon/128.png")),
    (256, include_bytes!("../assets/icon/256.png")),
];

#[allow(dead_code)] // kept for the monochrome mark, should it be wanted again
const GLYPH: &[(u32, &[u8])] = &[
    (16, include_bytes!("../assets/icon/glyph-16.png")),
    (32, include_bytes!("../assets/icon/glyph-32.png")),
    (64, include_bytes!("../assets/icon/glyph-64.png")),
];

/// The exact size if one is shipped, otherwise the largest, scaled once to `size`.
fn pick(table: &[(u32, &[u8])], size: usize) -> (Vec<u8>, u32, u32) {
    let size = size.max(1);
    let (_, bytes) = match table.iter().find(|(n, _)| *n as usize == size) {
        Some(entry) => *entry,
        None => *table.iter().max_by_key(|(n, _)| *n).expect("an icon table is never empty"),
    };
    let img = image::load_from_memory(bytes).expect("an embedded icon is a PNG").to_rgba8();
    let img = if img.width() as usize == size {
        img
    } else {
        image::imageops::resize(&img, size as u32, size as u32, image::imageops::FilterType::Lanczos3)
    };
    let (w, h) = (img.width(), img.height());
    (img.into_raw(), w, h)
}

/// RGBA pixels of the app icon at `size`: his artwork, full colour.
pub fn rgba(size: usize) -> (Vec<u8>, u32, u32) {
    pick(ART, size)
}

/// The white silhouette of the mark (no longer the notification-area icon: the tray shows
/// his mark in full colour, at the size the notification area draws it).
#[allow(dead_code)]
pub fn glyph(size: usize) -> (Vec<u8>, u32, u32) {
    pick(GLYPH, size)
}

/// The icon at `size`; `dots` is ignored, the artwork is not animated.
pub fn draw(size: usize, _dots: bool) -> (Vec<u8>, u32, u32) {
    rgba(size)
}

// ------------------------------------------------------------------ tiny PNG encoder

fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xffff_ffffu32;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 };
        }
    }
    !c
}

/// Uncompressed ("stored" deflate) RGBA PNG.
pub fn png(rgba: &[u8], w: u32, h: u32) -> Vec<u8> {
    let mut raw = Vec::with_capacity((w * 4 + 1) as usize * h as usize);
    for row in rgba.chunks_exact(w as usize * 4) {
        raw.push(0);
        raw.extend_from_slice(row);
    }
    let mut z = vec![0x78, 0x01];
    let chunks: Vec<&[u8]> = raw.chunks(65535).collect();
    for (i, c) in chunks.iter().enumerate() {
        z.push((i + 1 == chunks.len()) as u8);
        let n = c.len() as u16;
        z.extend_from_slice(&n.to_le_bytes());
        z.extend_from_slice(&(!n).to_le_bytes());
        z.extend_from_slice(c);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &x in &raw {
        a = (a + x as u32) % 65521;
        b = (b + a) % 65521;
    }
    z.extend_from_slice(&((b << 16) | a).to_be_bytes());

    let mut out = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    let mut chunk = |kind: &[u8], data: &[u8]| {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend_from_slice(data);
        out.extend_from_slice(&body);
        out.extend_from_slice(&crc32(&body).to_be_bytes());
    };
    let mut ihdr = vec![];
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    chunk(b"IHDR", &ihdr);
    chunk(b"IDAT", &z);
    chunk(b"IEND", &[]);
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_artwork_has_its_page_removed() {
        let (px, w, _) = super::rgba(64);
        let alpha = |x: usize, y: usize| px[(y * w as usize + x) * 4 + 3];
        assert_eq!(alpha(0, 0), 0, "the corner must be transparent, not white");
        assert_eq!(alpha(32, 32), 255, "the middle of the tile is opaque");
        // the rounded corners are partly covered, so the edge is anti-aliased
        assert!(px.chunks(4).filter(|p| (1..255).contains(&p[3])).count() > 20);
    }

    #[test]
    fn the_glyph_is_a_white_silhouette() {
        let (px, _, _) = super::glyph(32);
        let opaque: Vec<&[u8]> = px.chunks(4).filter(|p| p[3] > 200).collect();
        assert!(!opaque.is_empty(), "the silhouette has ink");
        assert!(opaque.iter().all(|p| p[0] == 255 && p[1] == 255 && p[2] == 255), "and it is white");
    }

    #[test]
    fn crc() {
        assert_eq!(super::crc32(b"IEND"), 0xae42_6082);
    }
}
