//! Draws AArchX.app's icon into an .iconset directory for iconutil: "AX" in the system font's black compressed cut, on
//! a near-black tile laid out on the standard macOS icon grid (an 824-point tile in a 1024-point canvas).
//!
//! ```text
//! aarchx-icon <dir>.iconset
//! ```

use std::path::Path;
use std::process::ExitCode;

use objc2::AnyThread;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::AnyObject;
use objc2_app_kit::{
    NSAffineTransformNSAppKitAdditions, NSAttributedStringNSExtendedStringDrawing, NSBezierPath, NSBitmapImageFileType,
    NSBitmapImageRep, NSColor, NSDeviceRGBColorSpace, NSFont, NSFontAttributeName, NSFontWeightBlack,
    NSFontWidthCompressed, NSForegroundColorAttributeName, NSGraphicsContext, NSKernAttributeName,
    NSStringDrawingOptions,
};
use objc2_foundation::{
    NSAffineTransform, NSAttributedString, NSDictionary, NSNumber, NSPoint, NSRect, NSSize, NSString,
};

fn draw(px: isize) -> Option<Retained<NSBitmapImageRep>> {
    // SAFETY: no planes are given, so the bitmap makes its own.
    let rep = unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(), std::ptr::null_mut(), px, px, 8, 4, true, false, NSDeviceRGBColorSpace, 0, 0,
        )
    }?;
    NSGraphicsContext::saveGraphicsState_class();
    let context = NSGraphicsContext::graphicsContextWithBitmapImageRep(&rep);
    NSGraphicsContext::setCurrentContext(context.as_deref());
    let grid = NSAffineTransform::transform();
    grid.scaleBy(px as f64 / 1024.0);
    grid.concat();

    NSColor::colorWithSRGBRed_green_blue_alpha(0.06, 0.06, 0.065, 1.0).setFill();
    let tile = NSRect::new(NSPoint::new(100.0, 100.0), NSSize::new(824.0, 824.0));
    NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(tile, 185.0, 185.0).fill();

    let size = 640.0;
    // SAFETY: font weight, width and attribute name constants, each attribute with a value of its class.
    let ax = unsafe {
        let font = NSFont::systemFontOfSize_weight_width(size, NSFontWeightBlack, NSFontWidthCompressed);
        let color = NSColor::colorWithSRGBRed_green_blue_alpha(0.97, 0.97, 0.95, 1.0);
        let kern = NSNumber::new_f64(size * -0.02);
        let attributes = NSDictionary::<NSString, AnyObject>::from_slices(
            &[NSFontAttributeName, NSForegroundColorAttributeName, NSKernAttributeName],
            &[&*font as &AnyObject, &color, &kern],
        );
        NSAttributedString::initWithString_attributes(
            NSAttributedString::alloc(),
            &NSString::from_str("AX"),
            Some(&attributes),
        )
    };
    // centred on the glyphs' own bounds, not the line's
    let b = ax.boundingRectWithSize_options_context(
        NSSize::new(4096.0, 4096.0),
        NSStringDrawingOptions::UsesDeviceMetrics,
        None,
    );
    let centre = NSPoint::new(
        512.0 - (b.origin.x + b.size.width * 0.5),
        512.0 - (b.origin.y + b.size.height * 0.5),
    );
    ax.drawWithRect_options_context(NSRect::new(centre, NSSize::ZERO), NSStringDrawingOptions::empty(), None);
    NSGraphicsContext::restoreGraphicsState_class();
    Some(rep)
}

fn png(px: isize) -> Option<Vec<u8>> {
    // SAFETY: no properties are given.
    let png =
        unsafe { draw(px)?.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) }?;
    Some(png.to_vec())
}

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    let (Some(dir), None) = (args.next(), args.next()) else {
        eprintln!("usage: aarchx-icon <dir>.iconset");
        return ExitCode::from(2);
    };
    let dir = Path::new(&dir);
    let _ = std::fs::create_dir_all(dir);
    for pt in [16, 32, 128, 256, 512] {
        for (scale, suffix) in [(1, ""), (2, "@2x")] {
            let name = format!("icon_{pt}x{pt}{suffix}.png");
            let written =
                autoreleasepool(|_| png(pt * scale)).is_some_and(|png| std::fs::write(dir.join(&name), png).is_ok());
            if !written {
                eprintln!("aarchx-icon: cannot write {name}");
                return ExitCode::FAILURE;
            }
        }
    }
    ExitCode::SUCCESS
}
