//! Takes pictures of one window. Only that window is captured, so the overlay never sees itself.

use crate::log;
use std::time::{Duration, Instant};
use windows::core::{factory, Interface, Result};
use windows::Foundation::TimeSpan;
use windows::Graphics::Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::WinRT::Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::UI::WindowsAndMessaging::GetClientRect;
use yumemiru_core::picture::Picture;

/// The inside of a window, without its title bar, in screen coordinates.
pub fn client_area(h: HWND) -> Option<RECT> {
    unsafe {
        let mut r = RECT::default();
        GetClientRect(h, &mut r).ok()?;
        let mut p = POINT::default();
        ClientToScreen(h, &mut p).ok().ok()?;
        (r.right > 100 && r.bottom > 100).then_some(RECT { left: p.x, top: p.y, right: p.x + r.right, bottom: p.y + r.bottom })
    }
}

pub struct Capture {
    window: HWND,
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    winrt: IDirect3DDevice,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    size: SizeInt32,
    staging: Option<(ID3D11Texture2D, u32, u32)>,
    /// The last logged sizes, to log them only when they change.
    shape: Option<(i32, i32, RECT, RECT)>,
    took: Option<[i32; 4]>,
    /// The window got another size, and no picture came since then.
    resized: Option<Instant>,
}

impl Capture {
    pub fn start(window: HWND, every_ms: i64) -> Result<Capture> {
        unsafe {
            let (mut device, mut context) = (None, None);
            let mut make = |by| {
                D3D11CreateDevice(
                    None,
                    by,
                    Default::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    None,
                    D3D11_SDK_VERSION,
                    Some(&mut device),
                    None,
                    Some(&mut context),
                )
            };
            // Without a graphics driver, as in some virtual PCs, Windows can do it in software.
            make(D3D_DRIVER_TYPE_HARDWARE).or_else(|_| make(D3D_DRIVER_TYPE_WARP))?;
            let (device, context) = (device.unwrap(), context.unwrap());
            let winrt: IDirect3DDevice = CreateDirect3D11DeviceFromDXGIDevice(&device.cast::<IDXGIDevice>()?)?.cast()?;
            let item: GraphicsCaptureItem = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?.CreateForWindow(window)?;
            let size = item.Size()?;
            let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&winrt, DirectXPixelFormat::B8G8R8A8UIntNormalized, 2, size)?;
            let session = pool.CreateCaptureSession(&item)?;
            let _ = session.SetIsCursorCaptureEnabled(false);
            // No yellow border, and only as many pictures as needed. Older Windows versions lack these, which is fine.
            let _ = session.SetIsBorderRequired(false);
            let _ = session.SetMinUpdateInterval(TimeSpan { duration: every_ms * 10_000 });
            session.StartCapture()?;
            Ok(Capture { window, device, context, winrt, pool, session, size, staging: None, shape: None, took: None, resized: None })
        }
    }

    /// Where the inside sits within the window: left, top, width, height.
    fn inside(&self) -> Option<[i32; 4]> {
        let mut outer = RECT::default();
        unsafe {
            DwmGetWindowAttribute(self.window, DWMWA_EXTENDED_FRAME_BOUNDS, &mut outer as *mut _ as _, size_of::<RECT>() as u32).ok()?
        };
        let r = client_area(self.window)?;
        Some([r.left - outer.left, r.top - outer.top, r.right - r.left, r.bottom - r.top])
    }

    /// Has the inside moved within the window since the last picture? A menu bar sliding in does that, and a still
    /// game sends no new picture, so what was read would end up in the wrong place.
    pub fn shifted(&self) -> bool {
        self.took.is_some() && self.took != self.inside() || self.resized.is_some_and(|t| t.elapsed() > Duration::from_millis(500))
    }

    /// The newest picture of the inside of the window, or `None` if nothing was drawn since the last call.
    pub fn grab(&mut self) -> Result<Option<Picture>> {
        let mut newest = None;
        while let Ok(f) = self.pool.TryGetNextFrame() {
            newest = Some(f);
        }
        let Some(frame) = newest else {
            // A graphics card that was reset, or got a new driver, sends nothing any more, just like a still game.
            unsafe { self.device.GetDeviceRemovedReason()? };
            return Ok(None);
        };
        let size = frame.ContentSize()?;
        if size != self.size {
            (self.size, self.resized) = (size, Some(Instant::now()));
            drop(frame);
            self.pool.Recreate(&self.winrt, DirectXPixelFormat::B8G8R8A8UIntNormalized, 2, size)?;
            return Ok(None);
        }
        unsafe {
            let tex: ID3D11Texture2D = frame.Surface()?.cast::<IDirect3DDxgiInterfaceAccess>()?.GetInterface()?;
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            tex.GetDesc(&mut desc);
            let mut outer = RECT::default();
            DwmGetWindowAttribute(self.window, DWMWA_EXTENDED_FRAME_BOUNDS, &mut outer as *mut _ as _, size_of::<RECT>() as u32)?;
            let Some(inner) = client_area(self.window) else { return Ok(None) };
            let shape = (size.Width, size.Height, outer, inner);
            if self.shape != Some(shape) {
                self.shape = Some(shape);
                let f = |r: RECT| format!("{},{} {}x{}", r.left, r.top, r.right - r.left, r.bottom - r.top);
                log!("picture {}x{}, window {}, inside {}", size.Width, size.Height, f(outer), f(inner));
            }
            let left = (inner.left - outer.left).max(0) as u32;
            let top = (inner.top - outer.top).max(0) as u32;
            let w = ((inner.right - inner.left) as u32).min(desc.Width.saturating_sub(left));
            let h = ((inner.bottom - inner.top) as u32).min(desc.Height.saturating_sub(top));
            if w < 100 || h < 100 {
                return Ok(None);
            }
            if self.staging.as_ref().is_none_or(|s| (s.1, s.2) != (w, h)) {
                let d = D3D11_TEXTURE2D_DESC {
                    Width: w,
                    Height: h,
                    Usage: D3D11_USAGE_STAGING,
                    BindFlags: 0,
                    CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                    MiscFlags: 0,
                    MipLevels: 1,
                    ArraySize: 1,
                    ..desc
                };
                let mut t = None;
                self.device.CreateTexture2D(&d, None, Some(&mut t))?;
                self.staging = Some((t.unwrap(), w, h));
            }
            let st = &self.staging.as_ref().unwrap().0;
            let b = D3D11_BOX { left, top, front: 0, right: left + w, bottom: top + h, back: 1 };
            self.context.CopySubresourceRegion(st, 0, 0, 0, 0, &tex, 0, Some(&b));
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            self.context.Map(st, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
            let mut p = Picture::new(w as usize, h as usize);
            for y in 0..h as usize {
                let row = std::slice::from_raw_parts((m.pData as *const u8).add(y * m.RowPitch as usize), w as usize * 4);
                p.px[y * w as usize * 4..][..w as usize * 4].copy_from_slice(row);
            }
            self.context.Unmap(st, 0);
            self.resized = None;
            self.took = Some([inner.left - outer.left, inner.top - outer.top, inner.right - inner.left, inner.bottom - inner.top]);
            Ok(Some(p))
        }
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}
