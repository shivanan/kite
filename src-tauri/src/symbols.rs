//! Draws the system's own icons (SF Symbols), which web pages can't use by name.
#![cfg(target_os = "macos")]

use base64::{engine::general_purpose::STANDARD, Engine};
use objc2::{AllocAnyThread, MainThreadMarker};
use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSCalibratedRGBColorSpace, NSFontWeightRegular, NSGraphicsContext, NSImage, NSImageSymbolConfiguration};
use objc2_foundation::{NSDictionary, NSPoint, NSRect, NSSize, NSString};
use std::collections::HashMap;

/// Kite's names, from the design system.
const NAMES: [(&str, &str); 49] = [
    ("inbox", "tray"), ("star", "star"), ("starred", "star.fill"), ("send", "paperplane"), ("draft", "pencil"), ("archive", "archivebox"),
    ("trash", "trash"), ("clip", "paperclip"), ("search", "magnifyingglass"), ("download", "arrow.down.to.line"), ("eye", "eye"),
    ("jump", "arrow.up.right"), ("reply", "arrowshape.turn.up.left"), ("forward", "arrowshape.turn.up.right"), ("tag", "tag"),
    ("clock", "clock"), ("compose", "square.and.pencil"), ("back", "chevron.left"), ("sort", "arrow.up.arrow.down"), ("undo", "arrow.uturn.backward"),
    ("add", "plus"), ("warning", "exclamationmark.triangle"), ("link", "link"), ("rail", "sidebar.right"),
    ("video", "video"), ("calendar", "calendar"), ("place", "mappin.and.ellipse"), ("people", "person.2"), ("folder", "folder"),
    ("more", "chevron.right"), ("close", "xmark"), ("up", "chevron.up"), ("down", "chevron.down"),
    ("mail", "envelope"), ("repeat", "repeat"), ("duplicate", "plus.square.on.square"),
    ("textsize", "textformat.size"), ("bold", "bold"), ("italic", "italic"), ("underline", "underline"), ("strike", "strikethrough"), ("colour", "paintpalette"),
    ("bullets", "list.bullet"), ("numbers", "list.number"), ("quote", "text.quote"), ("outdent", "decrease.indent"), ("indent", "increase.indent"), ("clear", "eraser"), ("scan", "text.magnifyingglass"),
];
/// Pixels. Icons are at most 16 points, so this stays sharp when text is enlarged.
const SIDE: f64 = 64.0;

/// Every icon as a `data:` address, to use as a mask.
pub fn all(_main: MainThreadMarker) -> HashMap<&'static str, String> {
    NAMES.iter().filter_map(|(name, symbol)| Some((*name, format!("data:image/png;base64,{}", STANDARD.encode(draw(symbol)?))))).collect()
}

fn draw(symbol: &str) -> Option<Vec<u8>> {
    let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(&NSString::from_str(symbol), None)?;
    let style = NSImageSymbolConfiguration::configurationWithPointSize_weight(SIDE * 0.78, unsafe { NSFontWeightRegular });
    let image = image.imageWithSymbolConfiguration(&style)?;
    let size = image.size();
    // Wide symbols shrink to fit; the others keep their natural size next to each other.
    let scale = (SIDE / size.width.max(size.height)).min(1.0);
    let (width, height) = (size.width * scale, size.height * scale);
    let pixels = unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(), std::ptr::null_mut(), SIDE as isize, SIDE as isize, 8, 4, true, false, NSCalibratedRGBColorSpace, 0, 0)
    }?;
    NSGraphicsContext::saveGraphicsState_class();
    NSGraphicsContext::setCurrentContext(Some(&*NSGraphicsContext::graphicsContextWithBitmapImageRep(&pixels)?));
    image.drawInRect(NSRect::new(NSPoint::new((SIDE - width) / 2.0, (SIDE - height) / 2.0), NSSize::new(width, height)));
    NSGraphicsContext::restoreGraphicsState_class();
    let png = unsafe { pixels.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) }?;
    Some(png.to_vec())
}
