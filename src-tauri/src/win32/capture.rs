//! Window screenshots for the grounding sidecar. PrintWindow renders the window itself, so windows stacked on top (and Cue's own
//! capture-excluded overlays) never appear in it. Physical pixels throughout; nothing is written to disk.
use crate::tutor::Rect;
use std::ffi::c_void;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS, HGDIOBJ,
};
use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;

const PW_RENDERFULLCONTENT: u32 = 2; // also captures GPU-composed (Chromium/XAML) content

/// A window image (uncompressed BMP, readable by the sidecar) and where its top-left pixel sits on the virtual desktop.
pub struct Shot {
    pub bmp: Vec<u8>,
    pub origin: Rect,
}

/// 32-bit top-down BMP of BGRA/BGRX pixels (alpha is ignored by the reader).
pub fn bmp_from_bgra(w: i32, h: i32, px: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(54 + px.len());
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(54 + px.len() as u32).to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&w.to_le_bytes());
    out.extend_from_slice(&(-h).to_le_bytes()); // negative height = rows top to bottom
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&[0; 24]); // BI_RGB; size, resolution and palette fields unused
    out.extend_from_slice(px);
    out
}

pub fn window(raw: isize) -> Option<Shot> {
    let hwnd = HWND(raw as *mut c_void);
    let mut r = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut r).ok()? };
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    if w <= 0 || h <= 0 {
        return None;
    }
    unsafe {
        let screen = GetDC(Some(hwnd));
        let dc = CreateCompatibleDC(Some(screen));
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut c_void = std::ptr::null_mut();
        let shot = CreateDIBSection(Some(screen), &info, DIB_RGB_COLORS, &mut bits, None, 0).ok().and_then(|bmp| {
            let old = SelectObject(dc, HGDIOBJ(bmp.0));
            let ok = PrintWindow(hwnd, dc, PRINT_WINDOW_FLAGS(PW_RENDERFULLCONTENT)).as_bool() && !bits.is_null();
            let out = ok.then(|| {
                let px = std::slice::from_raw_parts(bits as *const u8, (w as usize) * (h as usize) * 4);
                Shot { bmp: bmp_from_bgra(w, h, px), origin: Rect::new(r.left, r.top, w, h) }
            });
            SelectObject(dc, old);
            let _ = DeleteObject(HGDIOBJ(bmp.0));
            out
        });
        let _ = DeleteDC(dc);
        ReleaseDC(Some(hwnd), screen);
        shot
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bmp_header_describes_a_top_down_32_bit_image() {
        let px = vec![7u8; 3 * 2 * 4];
        let b = bmp_from_bgra(3, 2, &px);
        assert_eq!(&b[..2], b"BM");
        assert_eq!(u32::from_le_bytes(b[2..6].try_into().unwrap()) as usize, b.len());
        assert_eq!(u32::from_le_bytes(b[10..14].try_into().unwrap()), 54);
        assert_eq!(i32::from_le_bytes(b[18..22].try_into().unwrap()), 3);
        assert_eq!(i32::from_le_bytes(b[22..26].try_into().unwrap()), -2);
        assert_eq!(u16::from_le_bytes(b[28..30].try_into().unwrap()), 32);
        assert_eq!(&b[54..], &px[..]);
    }
}
