//! The few calls every part of the window is laid out with.

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{MainThreadMarker, Message};
use objc2_app_kit::{NSControlStateValue, NSControlStateValueOff, NSControlStateValueOn, NSFont, NSTextField};
use objc2_app_kit::{NSLayoutConstraint, NSLayoutFormatOptions, NSView};
use objc2_foundation::{NSArray, NSDictionary, NSString};

use crate::ns::ns;

pub fn label(text: &str, mtm: MainThreadMarker) -> Retained<NSTextField> {
    NSTextField::labelWithString(&ns(text), mtm)
}

pub fn small_font() -> Retained<NSFont> {
    NSFont::systemFontOfSize(NSFont::smallSystemFontSize())
}

pub fn state(on: bool) -> NSControlStateValue {
    if on {
        NSControlStateValueOn
    } else {
        NSControlStateValueOff
    }
}

pub fn unmask(view: &NSView) {
    view.setTranslatesAutoresizingMaskIntoConstraints(false);
}

pub fn activate(constraints: &[Retained<NSLayoutConstraint>]) {
    NSLayoutConstraint::activateConstraints(&NSArray::from_retained_slice(constraints));
}

/// Adds the constraints of each visual format, whose names are those of `views`, to `root`.
pub fn lay_out(root: &NSView, views: &[(&str, &NSView)], formats: &[&str]) {
    let names: Vec<Retained<NSString>> = views.iter().map(|(name, _)| ns(name)).collect();
    let names: Vec<&NSString> = names.iter().map(|n| &**n).collect();
    let objects: Vec<&AnyObject> = views.iter().map(|(_, v)| *v as &AnyObject).collect();
    let views = NSDictionary::from_slices(&names, &objects);
    for format in formats {
        // SAFETY: every name in the formats is a key of `views`, whose values are views.
        let constraints = unsafe {
            NSLayoutConstraint::constraintsWithVisualFormat_options_metrics_views(
                &ns(format),
                NSLayoutFormatOptions::empty(),
                None,
                &views,
            )
        };
        root.addConstraints(&constraints);
    }
}

/// Views of different classes as one array.
pub fn array_of(views: &[&NSView]) -> Retained<NSArray<NSView>> {
    let views: Vec<Retained<NSView>> = views.iter().map(|v| v.retain()).collect();
    NSArray::from_retained_slice(&views)
}
