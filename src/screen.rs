//! Pictures of the game window. All the Windows-only code is here.

use anyhow::Result;
use image::RgbImage;

/// Where the game's picture is on the desktop, in real pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[cfg(windows)]
mod imp {
    use super::*;
    use anyhow::{bail, ensure};
    use std::ptr::null_mut;
    use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM, POINT, RECT};
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::Win32::System::Threading::*;
    use windows_sys::Win32::UI::HiDpi::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    /// Without this, Windows display scaling gives the wrong window size.
    pub fn real_pixels() {
        unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    }

    /// Keeps this tool's own window out of pictures (Windows 10 2004 and later).
    pub fn hide_from_pictures(hwnd: isize) -> bool {
        unsafe { SetWindowDisplayAffinity(hwnd as HWND, WDA_EXCLUDEFROMCAPTURE) != 0 }
    }

    unsafe fn program(hwnd: HWND) -> Option<String> {
        unsafe {
            let mut pid = 0;
            GetWindowThreadProcessId(hwnd, &mut pid);
            // May only ask for the program's name.
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if process.is_null() {
                return None;
            }
            let mut name = [0u16; 1024];
            let mut n = name.len() as u32;
            let ok = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, name.as_mut_ptr(), &mut n);
            CloseHandle(process);
            let path = (ok != 0).then(|| String::from_utf16_lossy(&name[..n as usize]))?;
            path.rsplit('\\').next().map(str::to_lowercase)
        }
    }

    unsafe extern "system" fn each(hwnd: HWND, found: LPARAM) -> i32 {
        unsafe {
            let found = &mut *(found as *mut Vec<Area>);
            if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
                return 1;
            }
            let ours = match program(hwnd) {
                Some(name) => name == "aion2.exe",
                None => {
                    let mut title = [0u16; 256];
                    let n = GetWindowTextW(hwnd, title.as_mut_ptr(), title.len() as i32);
                    String::from_utf16_lossy(&title[..n.max(0) as usize]).starts_with("AION2")
                }
            };
            let (mut r, mut p) = (RECT::default(), POINT::default());
            if ours && GetClientRect(hwnd, &mut r) != 0 && ClientToScreen(hwnd, &mut p) != 0 {
                found.push(Area { x: p.x, y: p.y, width: r.right, height: r.bottom });
            }
            1
        }
    }

    /// The game's window, or None when it isn't running or is minimized.
    pub fn find_game() -> Option<Area> {
        let mut found: Vec<Area> = Vec::new();
        unsafe { EnumWindows(Some(each), &mut found as *mut _ as LPARAM) };
        found.retain(|a| a.width >= 640 && a.height >= 360);
        found.into_iter().max_by_key(|a| a.width as i64 * a.height as i64)
    }

    pub fn main_monitor() -> Area {
        let size = |i| unsafe { GetSystemMetrics(i) };
        Area { x: 0, y: 0, width: size(SM_CXSCREEN), height: size(SM_CYSCREEN) }
    }

    /// Copies a part of the desktop as it's shown.
    pub fn grab(a: Area) -> Result<RgbImage> {
        ensure!(a.width > 0 && a.height > 0, "the window has no size");
        let mut bgrx = vec![0u8; a.width as usize * a.height as usize * 4];
        let ok = unsafe {
            let desktop = GetDC(null_mut());
            if desktop.is_null() {
                bail!("Windows didn't give access to the screen");
            }
            let memory = CreateCompatibleDC(desktop);
            let bitmap = CreateCompatibleBitmap(desktop, a.width, a.height);
            let before = SelectObject(memory, bitmap);
            let copied = BitBlt(memory, 0, 0, a.width, a.height, desktop, a.x, a.y, SRCCOPY);
            SelectObject(memory, before);
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader = BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: a.width,
                biHeight: -a.height, // rows from the top down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..std::mem::zeroed()
            };
            let rows =
                GetDIBits(memory, bitmap, 0, a.height as u32, bgrx.as_mut_ptr().cast(), &mut info, DIB_RGB_COLORS);
            DeleteObject(bitmap);
            DeleteDC(memory);
            ReleaseDC(null_mut(), desktop);
            copied != 0 && rows == a.height
        };
        ensure!(ok, "Windows couldn't copy the screen");
        let rgb = bgrx.as_chunks::<4>().0.iter().flat_map(|p| [p[2], p[1], p[0]]).collect();
        Ok(RgbImage::from_raw(a.width as u32, a.height as u32, rgb).expect("the buffer has the picture's size"))
    }
}

#[cfg(not(windows))]
mod imp {
    use super::*;
    pub fn real_pixels() {}
    pub fn hide_from_pictures(_: isize) -> bool {
        false
    }
    pub fn find_game() -> Option<Area> {
        None
    }
    pub fn main_monitor() -> Area {
        Area { x: 0, y: 0, width: 0, height: 0 }
    }
    pub fn grab(_: Area) -> Result<RgbImage> {
        anyhow::bail!("taking pictures of the game only works on Windows")
    }
}

pub use imp::*;
