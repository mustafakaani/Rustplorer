use std::collections::HashMap;

use windows::core::{w, Interface, Result as WinResult};
use windows::Win32::Foundation::{HMODULE, HWND};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT, D2D_RECT_F, D2D_SIZE_U,
};
use windows_numerics::Vector2;
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap1, ID2D1Device, ID2D1DeviceContext, ID2D1Factory1,
    ID2D1SolidColorBrush, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
    D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1, D2D1_DEVICE_CONTEXT_OPTIONS_NONE,
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_ROUNDED_RECT,
    D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION,
};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_REGULAR,
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TRIMMING,
    DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP,
    DWRITE_WORD_WRAPPING_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    IDXGIDevice, IDXGIFactory2, IDXGISurface, IDXGISwapChain1, DXGI_SCALING_STRETCH,
    DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_USAGE_RENDER_TARGET_OUTPUT,
};
use windows::Win32::Graphics::Imaging::{CLSID_WICImagingFactory, IWICImagingFactory};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};

use crate::shell_integration::{
    extract_image_thumbnail_pbgra, extract_shell_icon_only_pbgra, extract_shell_icon_pbgra,
    extract_shell_thumbnail_pbgra, is_thumbnail_image_ext,
};

#[allow(dead_code)]
#[derive(Debug, Clone, Copy)]
pub enum TextStyle {
    Body,
    BodyRight,
    BodyCenterWrap,
    SemiBold,
    Caption,
    Header,
    Title,
    Glyph10,
    Glyph12,
    Glyph14,
    Glyph16,
    Glyph20,
}

/// Shared GPU & Typography resources reused across the main window and Acrylic popup menu.
#[allow(dead_code)]
pub struct GraphicsCore {
    pub d3d_device: ID3D11Device,
    pub dxgi_device: IDXGIDevice,
    pub dxgi_factory: IDXGIFactory2,
    pub d2d_factory: ID2D1Factory1,
    pub d2d_device: ID2D1Device,
    pub dcomp_device: IDCompositionDevice,
    pub dwrite_factory: IDWriteFactory,
    pub wic_factory: IWICImagingFactory,

    pub text_body: IDWriteTextFormat,
    pub text_body_right: IDWriteTextFormat,
    pub text_body_center_wrap: IDWriteTextFormat,
    pub text_semibold: IDWriteTextFormat,
    pub text_caption: IDWriteTextFormat,
    pub text_header: IDWriteTextFormat,
    pub text_title: IDWriteTextFormat,

    pub glyph_10: IDWriteTextFormat,
    pub glyph_12: IDWriteTextFormat,
    pub glyph_14: IDWriteTextFormat,
    pub glyph_16: IDWriteTextFormat,
    pub glyph_20: IDWriteTextFormat,
}

impl GraphicsCore {
    pub fn new() -> WinResult<Self> {
        unsafe {
            let mut d3d_device_opt: Option<ID3D11Device> = None;
            let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT;
            let hr = D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                flags,
                None,
                D3D11_SDK_VERSION,
                Some(&mut d3d_device_opt),
                None,
                None,
            );
            if hr.is_err() || d3d_device_opt.is_none() {
                // Clean software fallback if no hardware adapter is available (e.g., headless VM).
                D3D11CreateDevice(
                    None,
                    D3D_DRIVER_TYPE_WARP,
                    HMODULE::default(),
                    flags,
                    None,
                    D3D11_SDK_VERSION,
                    Some(&mut d3d_device_opt),
                    None,
                    None,
                )?;
            }
            let d3d_device = d3d_device_opt.unwrap();
            let dxgi_device: IDXGIDevice = d3d_device.cast()?;
            let dxgi_adapter = dxgi_device.GetAdapter()?;
            let dxgi_factory: IDXGIFactory2 = dxgi_adapter.GetParent()?;

            let d2d_factory: ID2D1Factory1 =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let d2d_device: ID2D1Device = d2d_factory.CreateDevice(&dxgi_device)?;
            let dcomp_device: IDCompositionDevice = DCompositionCreateDevice(&dxgi_device)?;
            let dwrite_factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let wic_factory: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;

            let make_text = |font: windows::core::PCWSTR,
                             size: f32,
                             weight,
                             align,
                             wrap: bool,
                             ellipsis: bool|
             -> WinResult<IDWriteTextFormat> {
                let fmt = dwrite_factory.CreateTextFormat(
                    font,
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    w!("en-US"),
                )?;
                fmt.SetTextAlignment(align)?;
                fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                fmt.SetWordWrapping(if wrap {
                    DWRITE_WORD_WRAPPING_WRAP
                } else {
                    DWRITE_WORD_WRAPPING_NO_WRAP
                })?;
                if ellipsis {
                    let trimming = DWRITE_TRIMMING {
                        granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                        delimiter: 0,
                        delimiterCount: 0,
                    };
                    let sign = dwrite_factory.CreateEllipsisTrimmingSign(&fmt)?;
                    fmt.SetTrimming(&trimming, &sign)?;
                }
                Ok(fmt)
            };

            let ui_font = w!("Segoe UI Variable Text");
            let ui_display = w!("Segoe UI Variable Display");
            let icon_font = w!("Segoe Fluent Icons");

            Ok(Self {
                text_body: make_text(
                    ui_font,
                    13.0,
                    DWRITE_FONT_WEIGHT_REGULAR,
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    false,
                    true,
                )?,
                text_body_right: make_text(
                    ui_font,
                    12.5,
                    DWRITE_FONT_WEIGHT_REGULAR,
                    DWRITE_TEXT_ALIGNMENT_TRAILING,
                    false,
                    true,
                )?,
                text_body_center_wrap: make_text(
                    ui_font,
                    12.0,
                    DWRITE_FONT_WEIGHT_REGULAR,
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    true,
                    true,
                )?,
                text_semibold: make_text(
                    ui_font,
                    13.0,
                    DWRITE_FONT_WEIGHT_SEMI_BOLD,
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    false,
                    true,
                )?,
                text_caption: make_text(
                    ui_font,
                    12.0,
                    DWRITE_FONT_WEIGHT_REGULAR,
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    false,
                    true,
                )?,
                text_header: make_text(
                    ui_font,
                    12.0,
                    DWRITE_FONT_WEIGHT_SEMI_BOLD,
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    false,
                    true,
                )?,
                text_title: make_text(
                    ui_display,
                    16.0,
                    DWRITE_FONT_WEIGHT_SEMI_BOLD,
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    false,
                    true,
                )?,
                glyph_10: make_text(
                    icon_font,
                    10.0,
                    DWRITE_FONT_WEIGHT_REGULAR,
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    false,
                    false,
                )?,
                glyph_12: make_text(
                    icon_font,
                    12.0,
                    DWRITE_FONT_WEIGHT_REGULAR,
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    false,
                    false,
                )?,
                glyph_14: make_text(
                    icon_font,
                    14.0,
                    DWRITE_FONT_WEIGHT_REGULAR,
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    false,
                    false,
                )?,
                glyph_16: make_text(
                    icon_font,
                    16.0,
                    DWRITE_FONT_WEIGHT_REGULAR,
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    false,
                    false,
                )?,
                glyph_20: make_text(
                    icon_font,
                    20.0,
                    DWRITE_FONT_WEIGHT_REGULAR,
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    false,
                    false,
                )?,
                d3d_device,
                dxgi_device,
                dxgi_factory,
                d2d_factory,
                d2d_device,
                dcomp_device,
                dwrite_factory,
                wic_factory,
            })
        }
    }

    pub fn format(&self, style: TextStyle) -> &IDWriteTextFormat {
        match style {
            TextStyle::Body => &self.text_body,
            TextStyle::BodyRight => &self.text_body_right,
            TextStyle::BodyCenterWrap => &self.text_body_center_wrap,
            TextStyle::SemiBold => &self.text_semibold,
            TextStyle::Caption => &self.text_caption,
            TextStyle::Header => &self.text_header,
            TextStyle::Title => &self.text_title,
            TextStyle::Glyph10 => &self.glyph_10,
            TextStyle::Glyph12 => &self.glyph_12,
            TextStyle::Glyph14 => &self.glyph_14,
            TextStyle::Glyph16 => &self.glyph_16,
            TextStyle::Glyph20 => &self.glyph_20,
        }
    }

    pub fn measure_text_width(&self, text: &str, style: TextStyle) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        let wide: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            if let Ok(layout) =
                self.dwrite_factory
                    .CreateTextLayout(&wide, self.format(style), 4096.0, 64.0)
            {
                let mut metrics = Default::default();
                if layout.GetMetrics(&mut metrics).is_ok() {
                    return metrics.widthIncludingTrailingWhitespace;
                }
            }
        }
        text.len() as f32 * 7.2
    }

    pub fn measure_prefix_width(&self, text: &str, char_count: usize, style: TextStyle) -> f32 {
        if char_count == 0 || text.is_empty() {
            return 0.0;
        }
        let prefix: String = text.chars().take(char_count).collect();
        self.measure_text_width(&prefix, style)
    }
}

/// Per-HWND DirectComposition + Flip-Model DXGI SwapChain + Direct2D rendering surface.
#[allow(dead_code)]
pub struct WindowSurface {
    pub swap_chain: IDXGISwapChain1,
    pub dcomp_target: IDCompositionTarget,
    pub dcomp_visual: IDCompositionVisual,
    pub d2d_context: ID2D1DeviceContext,
    pub target_bitmap: Option<ID2D1Bitmap1>,
    pub brush: ID2D1SolidColorBrush,
    pub width_px: u32,
    pub height_px: u32,
    pub dpi: f32,
    icon_cache_small: HashMap<String, Option<ID2D1Bitmap1>>,
    icon_cache_large: HashMap<String, Option<ID2D1Bitmap1>>,
    thumb_cache: HashMap<String, Option<(u32, u32, ID2D1Bitmap1)>>,
}

impl WindowSurface {
    pub fn new(
        core: &GraphicsCore,
        hwnd: HWND,
        width_px: u32,
        height_px: u32,
        dpi: f32,
    ) -> WinResult<Self> {
        let w = width_px.max(1);
        let h = height_px.max(1);
        unsafe {
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: w,
                Height: h,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                Stereo: false.into(),
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                Flags: 0,
            };

            let swap_chain = core
                .dxgi_factory
                .CreateSwapChainForComposition(&core.dxgi_device, &desc, None)?;

            let dcomp_target = core.dcomp_device.CreateTargetForHwnd(hwnd, true)?;
            let dcomp_visual = core.dcomp_device.CreateVisual()?;
            dcomp_visual.SetContent(&swap_chain)?;
            dcomp_target.SetRoot(&dcomp_visual)?;
            core.dcomp_device.Commit()?;

            let d2d_context = core
                .d2d_device
                .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            d2d_context.SetDpi(dpi, dpi);
            d2d_context.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            d2d_context.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);

            let brush = d2d_context.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 1.0,
                },
                None,
            )?;

            let mut surface = Self {
                swap_chain,
                dcomp_target,
                dcomp_visual,
                d2d_context,
                target_bitmap: None,
                brush,
                width_px: w,
                height_px: h,
                dpi,
                icon_cache_small: HashMap::new(),
                icon_cache_large: HashMap::new(),
                thumb_cache: HashMap::new(),
            };
            surface.create_target_bitmap()?;
            Ok(surface)
        }
    }

    fn create_target_bitmap(&mut self) -> WinResult<()> {
        unsafe {
            let back_buffer: IDXGISurface = self.swap_chain.GetBuffer(0)?;
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: self.dpi,
                dpiY: self.dpi,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                ..Default::default()
            };
            let bitmap = self
                .d2d_context
                .CreateBitmapFromDxgiSurface(&back_buffer, Some(&props))?;
            self.d2d_context.SetTarget(&bitmap);
            self.target_bitmap = Some(bitmap);
            Ok(())
        }
    }

    pub fn resize(&mut self, width_px: u32, height_px: u32) -> WinResult<()> {
        let w = width_px.max(1);
        let h = height_px.max(1);
        if w == self.width_px && h == self.height_px {
            return Ok(());
        }
        unsafe {
            self.d2d_context.SetTarget(None);
            self.target_bitmap = None;
            self.swap_chain.ResizeBuffers(
                0,
                w,
                h,
                DXGI_FORMAT_B8G8R8A8_UNORM,
                windows::Win32::Graphics::Dxgi::DXGI_SWAP_CHAIN_FLAG(0),
            )?;
            self.width_px = w;
            self.height_px = h;
            self.create_target_bitmap()?;
        }
        Ok(())
    }

    pub fn set_dpi(&mut self, dpi: f32) {
        if (dpi - self.dpi).abs() < 0.1 {
            return;
        }
        self.dpi = dpi;
        unsafe {
            self.d2d_context.SetDpi(dpi, dpi);
            self.d2d_context.SetTarget(None);
            self.target_bitmap = None;
        }
        let _ = self.create_target_bitmap();
    }

    pub fn width_dip(&self) -> f32 {
        self.width_px as f32 * 96.0 / self.dpi
    }

    pub fn height_dip(&self) -> f32 {
        self.height_px as f32 * 96.0 / self.dpi
    }

    pub fn begin_frame(&self) {
        unsafe {
            self.d2d_context.BeginDraw();
            // Clear to fully transparent so DWM Mica / Acrylic shines directly through.
            self.d2d_context.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));
        }
    }

    pub fn end_frame(&self) -> WinResult<()> {
        unsafe {
            self.d2d_context.EndDraw(None, None)?;
            self.swap_chain
                .Present(0, windows::Win32::Graphics::Dxgi::DXGI_PRESENT(0))
                .ok()?;
            Ok(())
        }
    }

    #[inline]
    pub fn fill_rect(&self, rect: D2D_RECT_F, color: D2D1_COLOR_F) {
        unsafe {
            self.brush.SetColor(&color);
            self.d2d_context.FillRectangle(&rect, &self.brush);
        }
    }

    #[inline]
    pub fn stroke_rect(&self, rect: D2D_RECT_F, color: D2D1_COLOR_F, width: f32) {
        unsafe {
            self.brush.SetColor(&color);
            self.d2d_context.DrawRectangle(&rect, &self.brush, width, None);
        }
    }

    #[inline]
    pub fn fill_rounded_rect(&self, rect: D2D_RECT_F, radius: f32, color: D2D1_COLOR_F) {
        unsafe {
            self.brush.SetColor(&color);
            let rr = D2D1_ROUNDED_RECT {
                rect,
                radiusX: radius,
                radiusY: radius,
            };
            self.d2d_context.FillRoundedRectangle(&rr, &self.brush);
        }
    }

    #[inline]
    pub fn stroke_rounded_rect(
        &self,
        rect: D2D_RECT_F,
        radius: f32,
        color: D2D1_COLOR_F,
        width: f32,
    ) {
        unsafe {
            self.brush.SetColor(&color);
            let rr = D2D1_ROUNDED_RECT {
                rect,
                radiusX: radius,
                radiusY: radius,
            };
            self.d2d_context
                .DrawRoundedRectangle(&rr, &self.brush, width, None);
        }
    }

    #[inline]
    pub fn draw_line(&self, x1: f32, y1: f32, x2: f32, y2: f32, color: D2D1_COLOR_F, width: f32) {
        unsafe {
            self.brush.SetColor(&color);
            self.d2d_context.DrawLine(
                Vector2 { X: x1, Y: y1 },
                Vector2 { X: x2, Y: y2 },
                &self.brush,
                width,
                None,
            );
        }
    }

    #[inline]
    pub fn draw_text(
        &self,
        text: &str,
        rect: D2D_RECT_F,
        style: TextStyle,
        color: D2D1_COLOR_F,
        core: &GraphicsCore,
    ) {
        if text.is_empty() {
            return;
        }
        let wide: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            self.brush.SetColor(&color);
            self.d2d_context.DrawText(
                &wide,
                core.format(style),
                &rect,
                &self.brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }

    #[inline]
    pub fn push_clip(&self, rect: D2D_RECT_F) {
        unsafe {
            self.d2d_context
                .PushAxisAlignedClip(&rect, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        }
    }

    #[inline]
    pub fn pop_clip(&self) {
        unsafe {
            self.d2d_context.PopAxisAlignedClip();
        }
    }

    /// Draws a cached native Shell icon, loading it lazily via `SHGetFileInfoW` on first draw.
    pub fn draw_shell_icon(
        &mut self,
        icon_key: &str,
        large: bool,
        rect: D2D_RECT_F,
        opacity: f32,
        core: &GraphicsCore,
    ) {
        let cache = if large {
            &mut self.icon_cache_large
        } else {
            &mut self.icon_cache_small
        };

        if !cache.contains_key(icon_key) {
            let bmp = extract_shell_icon_pbgra(icon_key, large, &core.wic_factory).and_then(
                |(w, h, pixels)| unsafe {
                    let props = D2D1_BITMAP_PROPERTIES1 {
                        pixelFormat: D2D1_PIXEL_FORMAT {
                            format: DXGI_FORMAT_B8G8R8A8_UNORM,
                            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                        },
                        dpiX: 96.0,
                        dpiY: 96.0,
                        ..Default::default()
                    };
                    self.d2d_context
                        .CreateBitmap(
                            D2D_SIZE_U { width: w, height: h },
                            Some(pixels.as_ptr() as *const _),
                            w * 4,
                            &props,
                        )
                        .ok()
                },
            );
            cache.insert(icon_key.to_string(), bmp);
        }

        if let Some(Some(bitmap)) = cache.get(icon_key) {
            unsafe {
                self.d2d_context.DrawBitmap(
                    bitmap,
                    Some(&rect),
                    opacity,
                    windows::Win32::Graphics::Direct2D::D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                    None,
                    None,
                );
            }
        }
    }

    #[allow(dead_code)]
    pub fn clear_thumb_cache(&mut self) {
        self.thumb_cache.clear();
    }

    /// Draws a crisp high-resolution native Shell icon (`SIIGBF_ICONONLY`) for folders in the
    /// Details pane preview, falling back to `draw_shell_icon`.
    pub fn draw_shell_icon_large(
        &mut self,
        path: &std::path::Path,
        fallback_key: &str,
        max_dim: u32,
        rect: D2D_RECT_F,
        opacity: f32,
        core: &GraphicsCore,
    ) {
        let key = format!("__ICONONLY__:{}@{}", path.to_string_lossy(), max_dim);
        if !self.thumb_cache.contains_key(&key) {
            if self.thumb_cache.len() > 280 {
                self.thumb_cache.clear();
            }
            let raw = extract_shell_icon_only_pbgra(path, max_dim as i32, &core.wic_factory);
            let entry = raw.and_then(|(w, h, pixels)| unsafe {
                let props = D2D1_BITMAP_PROPERTIES1 {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 96.0,
                    dpiY: 96.0,
                    ..Default::default()
                };
                self.d2d_context
                    .CreateBitmap(
                        D2D_SIZE_U { width: w, height: h },
                        Some(pixels.as_ptr() as *const _),
                        w * 4,
                        &props,
                    )
                    .ok()
                    .map(|bmp| (w, h, bmp))
            });
            self.thumb_cache.insert(key.clone(), entry);
        }

        if let Some(Some((w, h, bitmap))) = self.thumb_cache.get(&key) {
            let box_w = (rect.right - rect.left).max(1.0);
            let box_h = (rect.bottom - rect.top).max(1.0);
            let scale = (box_w / *w as f32).min(box_h / *h as f32);
            let dw = *w as f32 * scale;
            let dh = *h as f32 * scale;
            let dx = rect.left + (box_w - dw) * 0.5;
            let dy = rect.top + (box_h - dh) * 0.5;
            let dst = D2D_RECT_F {
                left: dx,
                top: dy,
                right: dx + dw,
                bottom: dy + dh,
            };
            unsafe {
                self.d2d_context.DrawBitmap(
                    bitmap,
                    Some(&dst),
                    opacity,
                    windows::Win32::Graphics::Direct2D::D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                    None,
                    None,
                );
            }
        } else {
            self.draw_shell_icon(fallback_key, true, rect, opacity, core);
        }
    }

    /// Draws a cached native Windows Shell thumbnail (`IShellItemImageFactory`: video frames,
    /// folder peek previews, custom folder icons, photos), falling back to WIC for images.
    pub fn draw_shell_thumbnail(
        &mut self,
        path: &std::path::Path,
        ext: &str,
        max_dim: u32,
        rect: D2D_RECT_F,
        opacity: f32,
        core: &GraphicsCore,
    ) -> bool {
        let key = format!("{}@{}", path.to_string_lossy(), max_dim);
        if !self.thumb_cache.contains_key(&key) {
            if self.thumb_cache.len() > 280 {
                self.thumb_cache.clear();
            }
            let raw = extract_shell_thumbnail_pbgra(path, max_dim as i32, &core.wic_factory)
                .or_else(|| {
                    if is_thumbnail_image_ext(ext) {
                        extract_image_thumbnail_pbgra(path, max_dim, &core.wic_factory)
                    } else {
                        None
                    }
                });
            let entry = raw.and_then(|(w, h, pixels)| unsafe {
                let props = D2D1_BITMAP_PROPERTIES1 {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 96.0,
                    dpiY: 96.0,
                    ..Default::default()
                };
                self.d2d_context
                    .CreateBitmap(
                        D2D_SIZE_U { width: w, height: h },
                        Some(pixels.as_ptr() as *const _),
                        w * 4,
                        &props,
                    )
                    .ok()
                    .map(|bmp| (w, h, bmp))
            });
            self.thumb_cache.insert(key.clone(), entry);
        }

        if let Some(Some((w, h, bitmap))) = self.thumb_cache.get(&key) {
            let box_w = (rect.right - rect.left).max(1.0);
            let box_h = (rect.bottom - rect.top).max(1.0);
            let scale = (box_w / *w as f32).min(box_h / *h as f32);
            let dw = *w as f32 * scale;
            let dh = *h as f32 * scale;
            let dx = rect.left + (box_w - dw) * 0.5;
            let dy = rect.top + (box_h - dh) * 0.5;
            let dst = D2D_RECT_F {
                left: dx,
                top: dy,
                right: dx + dw,
                bottom: dy + dh,
            };
            unsafe {
                self.d2d_context.DrawBitmap(
                    bitmap,
                    Some(&dst),
                    opacity,
                    windows::Win32::Graphics::Direct2D::D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                    None,
                    None,
                );
            }
            return true;
        }
        false
    }

    /// Draws a cached real WIC image thumbnail fitted inside `rect` (preserving aspect ratio).
    /// Returns `true` if drawn, or `false` to fall back to the file's Shell icon.
    #[allow(dead_code)]
    pub fn draw_image_thumbnail(
        &mut self,
        path: &std::path::Path,
        max_dim: u32,
        rect: D2D_RECT_F,
        opacity: f32,
        core: &GraphicsCore,
    ) -> bool {
        let key = path.to_string_lossy().to_string();
        if !self.thumb_cache.contains_key(&key) {
            if self.thumb_cache.len() > 256 {
                self.thumb_cache.clear();
            }
            let entry = extract_image_thumbnail_pbgra(path, max_dim, &core.wic_factory).and_then(
                |(w, h, pixels)| unsafe {
                    let props = D2D1_BITMAP_PROPERTIES1 {
                        pixelFormat: D2D1_PIXEL_FORMAT {
                            format: DXGI_FORMAT_B8G8R8A8_UNORM,
                            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                        },
                        dpiX: 96.0,
                        dpiY: 96.0,
                        ..Default::default()
                    };
                    self.d2d_context
                        .CreateBitmap(
                            D2D_SIZE_U { width: w, height: h },
                            Some(pixels.as_ptr() as *const _),
                            w * 4,
                            &props,
                        )
                        .ok()
                        .map(|bmp| (w, h, bmp))
                },
            );
            self.thumb_cache.insert(key.clone(), entry);
        }

        if let Some(Some((w, h, bitmap))) = self.thumb_cache.get(&key) {
            let box_w = (rect.right - rect.left).max(1.0);
            let box_h = (rect.bottom - rect.top).max(1.0);
            let scale = (box_w / *w as f32).min(box_h / *h as f32);
            let dw = *w as f32 * scale;
            let dh = *h as f32 * scale;
            let dx = rect.left + (box_w - dw) * 0.5;
            let dy = rect.top + (box_h - dh) * 0.5;
            let dst = D2D_RECT_F {
                left: dx,
                top: dy,
                right: dx + dw,
                bottom: dy + dh,
            };
            unsafe {
                self.d2d_context.DrawBitmap(
                    bitmap,
                    Some(&dst),
                    opacity,
                    windows::Win32::Graphics::Direct2D::D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                    None,
                    None,
                );
            }
            return true;
        }
        false
    }

    #[allow(dead_code)]
    pub fn clear_icon_cache(&mut self) {
        self.icon_cache_small.clear();
        self.icon_cache_large.clear();
        self.thumb_cache.clear();
    }
}
