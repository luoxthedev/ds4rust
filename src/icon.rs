//! Icônes : celle de l'application (ressource de l'exécutable) et l'icône de
//! batterie dessinée à la volée pour la zone de notification.

use std::mem::{size_of, zeroed};
use std::ptr::null_mut;

use windows_sys::Win32::Graphics::Gdi::{
    CreateBitmap, CreateDIBSection, DeleteObject, GetDC, ReleaseDC, BITMAPINFO, BITMAPV5HEADER, BI_BITFIELDS,
    DIB_RGB_COLORS,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateIconIndirect, GetSystemMetrics, LoadIconW, LoadImageW, HICON, ICONINFO, IDI_APPLICATION, IMAGE_ICON,
    LR_DEFAULTCOLOR, SM_CXICON, SM_CXSMICON,
};

use crate::dualsense::{Battery, Power};

/// Icône de l'application à la taille voulue (repli : icône Windows générique).
pub fn app_icon(small: bool) -> HICON {
    unsafe {
        let size = GetSystemMetrics(if small { SM_CXSMICON } else { SM_CXICON });
        let module = GetModuleHandleW(std::ptr::null());
        // Ressource numéro 1 (voir res/ds4rust.rc).
        let icon = LoadImageW(module, 1 as _, IMAGE_ICON, size, size, LR_DEFAULTCOLOR);
        if icon.is_null() {
            LoadIconW(null_mut(), IDI_APPLICATION)
        } else {
            icon
        }
    }
}

const GREEN: u32 = 0xFF43A047;
const ORANGE: u32 = 0xFFFB8C00;
const RED: u32 = 0xFFE53935;
const BLUE: u32 = 0xFF1E88E5;

/// Icône de batterie pour la zone de notification. Le contour s'adapte à la
/// couleur de la barre des tâches ; le remplissage suit le niveau.
/// L'appelant doit la libérer avec `DestroyIcon` quand il la remplace.
pub fn battery_icon(battery: Option<Battery>, light_taskbar: bool) -> Option<HICON> {
    let size = unsafe { GetSystemMetrics(SM_CXSMICON) }.clamp(16, 64);
    let pixels = draw_battery(size as usize, battery, light_taskbar);
    unsafe { icon_from_pixels(size, &pixels) }
}

fn draw_battery(s: usize, battery: Option<Battery>, light_taskbar: bool) -> Vec<u32> {
    let mut px = vec![0u32; s * s];
    let outline = if light_taskbar { 0xFF202020 } else { 0xFFF2F2F2 };
    let sf = s as f32;
    let stroke = ((sf / 14.0).round() as usize).max(1);
    let x0 = (sf * 0.04).round() as usize;
    let x1 = (sf * 0.86).round() as usize; // exclusif
    let y0 = (sf * 0.24).round() as usize;
    let y1 = (sf * 0.78).round() as usize; // exclusif
    let mut fill = |x: usize, y: usize, w: usize, h: usize, color: u32| {
        for yy in y..(y + h).min(s) {
            for xx in x..(x + w).min(s) {
                px[yy * s + xx] = color;
            }
        }
    };
    // Contour du corps.
    fill(x0, y0, x1 - x0, stroke, outline);
    fill(x0, y1 - stroke, x1 - x0, stroke, outline);
    fill(x0, y0, stroke, y1 - y0, outline);
    fill(x1 - stroke, y0, stroke, y1 - y0, outline);
    // Borne.
    let nub_h = ((y1 - y0) as f32 * 0.4).round() as usize;
    let nub_y = y0 + ((y1 - y0) - nub_h) / 2;
    let nub_w = ((sf * 0.1).round() as usize).max(1);
    fill(x1, nub_y, nub_w, nub_h, outline);
    // Remplissage selon le niveau.
    if let Some(b) = battery {
        let gap = if s >= 20 { 1 } else { 0 };
        let ix = x0 + stroke + gap;
        let iy = y0 + stroke + gap;
        let iw = (x1 - stroke - gap).saturating_sub(ix);
        let ih = (y1 - stroke - gap).saturating_sub(iy);
        let color = match b.power {
            Power::Charging => BLUE,
            Power::Full => GREEN,
            Power::Error => RED,
            Power::Discharging if b.percent > 50 => GREEN,
            Power::Discharging if b.percent > 20 => ORANGE,
            Power::Discharging => RED,
        };
        let percent = if b.power == Power::Error { 100 } else { b.percent.min(100) as usize };
        let w = (iw * percent).div_ceil(100).max(1).min(iw);
        fill(ix, iy, w, ih, color);
    }
    px
}

unsafe fn icon_from_pixels(size: i32, pixels: &[u32]) -> Option<HICON> {
    let mut header: BITMAPV5HEADER = zeroed();
    header.bV5Size = size_of::<BITMAPV5HEADER>() as u32;
    header.bV5Width = size;
    header.bV5Height = -size; // de haut en bas
    header.bV5Planes = 1;
    header.bV5BitCount = 32;
    header.bV5Compression = BI_BITFIELDS;
    header.bV5RedMask = 0x00FF_0000;
    header.bV5GreenMask = 0x0000_FF00;
    header.bV5BlueMask = 0x0000_00FF;
    header.bV5AlphaMask = 0xFF00_0000;

    let screen = GetDC(null_mut());
    let mut bits: *mut core::ffi::c_void = null_mut();
    let color = CreateDIBSection(
        screen,
        (&header as *const BITMAPV5HEADER).cast::<BITMAPINFO>(),
        DIB_RGB_COLORS,
        &mut bits,
        null_mut(),
        0,
    );
    ReleaseDC(null_mut(), screen);
    if color.is_null() || bits.is_null() {
        if !color.is_null() {
            DeleteObject(color);
        }
        return None;
    }
    std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits.cast::<u32>(), pixels.len());

    let mask_row = (size as usize).div_ceil(16) * 2;
    let mask_bits = vec![0u8; mask_row * size as usize];
    let mask = CreateBitmap(size, size, 1, 1, mask_bits.as_ptr().cast());

    let info = ICONINFO { fIcon: 1, xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color };
    let icon = CreateIconIndirect(&info);
    DeleteObject(color);
    DeleteObject(mask);
    (!icon.is_null()).then_some(icon)
}
