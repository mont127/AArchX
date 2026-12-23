//! The window's own views: the library's drop area, its tiles, and the flipped view a scroll view's content needs.

use std::cell::{Cell, OnceCell, RefCell};
use std::rc::{Rc, Weak};

use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSBezierPath, NSCollectionViewItem, NSColor, NSDragOperation, NSDraggingInfo, NSEvent, NSFont, NSFontWeightMedium,
    NSImageScaling, NSImageView, NSLineBreakMode, NSMenu, NSPasteboardTypeFileURL,
    NSPasteboardURLReadingFileURLsOnlyKey, NSTextAlignment, NSTextField, NSView,
};
use objc2_foundation::{
    NSArray, NSBundle, NSDictionary, NSInsetRect, NSNumber, NSPoint, NSRect, NSSize, NSString, NSURL,
};

use crate::delegate::AppDelegate;
use crate::layout::{activate, label, unmask};
use crate::macho::Kind;
use crate::ns::ns;
use crate::run::Item;

define_class!(
    /// A scroll view's content starts at the top only in a flipped view.
    // SAFETY: NSView may be subclassed freely, and this adds no state.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "FlippedView"]
    pub struct FlippedView;

    impl FlippedView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }
    }
);

impl FlippedView {
    pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
        // SAFETY: NSView's init.
        unsafe { msg_send![Self::alloc(mtm), init] }
    }
}

#[derive(Default)]
pub struct DropState {
    hot: Cell<bool>,
    empty: Cell<bool>,
}

define_class!(
    /// The library's area: takes dropped files, and outlines itself while empty or while something is dragged over it.
    // SAFETY: NSView may be subclassed freely; the ivars are set before its initializer runs.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "DropArea"]
    #[ivars = DropState]
    pub struct DropArea;

    impl DropArea {
        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            let (hot, empty) = (self.ivars().hot.get(), self.ivars().empty.get());
            if !hot && !empty {
                return;
            }
            let outline = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(
                NSInsetRect(self.bounds(), 10.0, 10.0),
                12.0,
                12.0,
            );
            let dash = [6.0, 5.0];
            // SAFETY: two lengths, as the count says.
            unsafe { outline.setLineDash_count_phase(dash.as_ptr(), 2, 0.0) };
            outline.setLineWidth(if hot { 2.0 } else { 1.5 });
            if hot {
                NSColor::controlAccentColor().setStroke();
            } else {
                NSColor::tertiaryLabelColor().setStroke();
            }
            outline.stroke();
        }

        #[unsafe(method(draggingEntered:))]
        fn dragging_entered(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
            if paths_from(info).is_empty() {
                return NSDragOperation::None;
            }
            self.set_hot(true);
            NSDragOperation::Copy
        }

        #[unsafe(method(draggingExited:))]
        fn dragging_exited(&self, _info: Option<&ProtocolObject<dyn NSDraggingInfo>>) {
            self.set_hot(false);
        }

        /// One program dropped is added and run, as a droplet would; several are only added, so a whole folder of
        /// apps does not start at once.
        #[unsafe(method(performDragOperation:))]
        fn perform_drag_operation(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> bool {
            self.set_hot(false);
            let paths = paths_from(info);
            AppDelegate::shared().add_paths(&paths, paths.len() == 1);
            !paths.is_empty()
        }
    }
);

fn paths_from(info: &ProtocolObject<dyn NSDraggingInfo>) -> Vec<String> {
    let only_files = NSNumber::new_bool(true);
    // SAFETY: the option takes a boolean number, and only URLs are asked for.
    let objects = unsafe {
        let options = NSDictionary::<NSString, AnyObject>::from_slices(
            &[NSPasteboardURLReadingFileURLsOnlyKey],
            &[&*only_files as &AnyObject],
        );
        let classes = NSArray::from_slice(&[objc2::class!(NSURL)]);
        info.draggingPasteboard()
            .readObjectsForClasses_options(&classes, Some(&options))
    };
    objects
        .iter()
        .flat_map(|urls| urls.iter())
        .filter_map(|u| Some(u.downcast_ref::<NSURL>()?.path()?.to_string()))
        .collect()
}

impl DropArea {
    pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(DropState::default());
        // SAFETY: NSView's designated initializer.
        let this: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: NSRect::ZERO] };
        // SAFETY: a pasteboard type constant.
        this.registerForDraggedTypes(&NSArray::from_slice(&[unsafe { NSPasteboardTypeFileURL }]));
        this
    }

    fn set_hot(&self, hot: bool) {
        self.ivars().hot.set(hot);
        self.setNeedsDisplay(true);
    }

    pub fn set_empty(&self, empty: bool) {
        self.ivars().empty.set(empty);
        self.setNeedsDisplay(true);
    }
}

#[derive(Default)]
pub struct TileState {
    item: RefCell<Weak<Item>>,
    selected: Cell<bool>,
}

define_class!(
    /// A library tile: the program's icon, its name, and one line saying what it is or that it is running.
    // SAFETY: NSView may be subclassed freely; the ivars are set before its initializer runs.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "TileView"]
    #[ivars = TileState]
    pub struct TileView;

    impl TileView {
        #[unsafe(method(wantsUpdateLayer))]
        fn wants_update_layer(&self) -> bool {
            true
        }

        #[unsafe(method(updateLayer))]
        fn update_layer(&self) {
            let color = if self.ivars().selected.get() {
                NSColor::controlAccentColor().colorWithAlphaComponent(0.22)
            } else {
                NSColor::clearColor()
            };
            // SAFETY: CALayer's cornerRadius is a CGFloat and its backgroundColor a CGColorRef it retains.
            unsafe {
                let layer: Option<Retained<AnyObject>> = msg_send![self, layer];
                if let Some(layer) = layer {
                    let _: () = msg_send![&layer, setCornerRadius: 10.0f64];
                    let _: () = msg_send![&layer, setBackgroundColor: &*color.CGColor()];
                }
            }
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            // SAFETY: NSView's own mouseDown:.
            let _: () = unsafe { msg_send![super(self), mouseDown: event] };
            if event.clickCount() == 2
                && let Some(item) = self.item()
            {
                AppDelegate::shared().run_item(&item, false, false);
            }
        }

        #[unsafe(method_id(menuForEvent:))]
        fn menu_for_event(&self, _event: &NSEvent) -> Option<Retained<NSMenu>> {
            self.item().map(|item| AppDelegate::shared().menu_for_item(&item))
        }
    }
);

impl TileView {
    fn new(mtm: MainThreadMarker, frame: NSRect) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(TileState::default());
        // SAFETY: NSView's designated initializer.
        unsafe { msg_send![super(this), initWithFrame: frame] }
    }

    fn item(&self) -> Option<Rc<Item>> {
        self.ivars().item.borrow().upgrade()
    }
}

define_class!(
    // SAFETY: NSCollectionViewItem is meant to be subclassed; the ivars are set in its designated initializer.
    #[unsafe(super(NSCollectionViewItem))]
    #[thread_kind = MainThreadOnly]
    #[name = "Tile"]
    #[ivars = OnceCell<Retained<NSTextField>>]
    pub struct Tile;

    impl Tile {
        #[unsafe(method_id(initWithNibName:bundle:))]
        fn init_with_nib(
            this: Allocated<Self>,
            nib: Option<&NSString>,
            bundle: Option<&NSBundle>,
        ) -> Option<Retained<Self>> {
            let this = this.set_ivars(OnceCell::new());
            // SAFETY: the superclass's designated initializer, with the arguments given.
            unsafe { msg_send![super(this), initWithNibName: nib, bundle: bundle] }
        }

        #[unsafe(method(loadView))]
        fn load_view(&self) {
            self.build();
        }

        #[unsafe(method(setSelected:))]
        fn set_selected(&self, selected: bool) {
            // SAFETY: the superclass's setter.
            let _: () = unsafe { msg_send![super(self), setSelected: selected] };
            let view = self.view();
            if let Some(tile) = view.downcast_ref::<TileView>() {
                tile.ivars().selected.set(selected);
                tile.setNeedsDisplay(true);
            }
        }
    }
);

impl Tile {
    fn build(&self) {
        let mtm = self.mtm();
        let view = TileView::new(mtm, NSRect::new(NSPoint::ZERO, NSSize::new(132.0, 136.0)));
        view.setWantsLayer(true);
        let icon = NSImageView::new(mtm);
        icon.setImageScaling(NSImageScaling::ScaleProportionallyUpOrDown);
        let name = label("", mtm);
        // SAFETY: a font weight constant.
        name.setFont(Some(&NSFont::systemFontOfSize_weight(12.0, unsafe {
            NSFontWeightMedium
        })));
        name.setAlignment(NSTextAlignment::Center);
        name.setMaximumNumberOfLines(2);
        name.setLineBreakMode(NSLineBreakMode::ByTruncatingMiddle);
        if let Some(cell) = name.cell() {
            cell.setWraps(true);
        }
        let caption = label("", mtm);
        caption.setFont(Some(&NSFont::systemFontOfSize(11.0)));
        caption.setAlignment(NSTextAlignment::Center);
        caption.setTextColor(Some(&NSColor::secondaryLabelColor()));
        for sub in [&*icon as &NSView, &name, &caption] {
            unmask(sub);
            view.addSubview(sub);
        }
        activate(&[
            icon.topAnchor()
                .constraintEqualToAnchor_constant(&view.topAnchor(), 10.0),
            icon.centerXAnchor().constraintEqualToAnchor(&view.centerXAnchor()),
            icon.widthAnchor().constraintEqualToConstant(64.0),
            icon.heightAnchor().constraintEqualToConstant(64.0),
            name.topAnchor()
                .constraintEqualToAnchor_constant(&icon.bottomAnchor(), 6.0),
            name.leadingAnchor()
                .constraintEqualToAnchor_constant(&view.leadingAnchor(), 6.0),
            name.trailingAnchor()
                .constraintEqualToAnchor_constant(&view.trailingAnchor(), -6.0),
            caption
                .topAnchor()
                .constraintEqualToAnchor_constant(&name.bottomAnchor(), 2.0),
            caption
                .leadingAnchor()
                .constraintEqualToAnchor_constant(&view.leadingAnchor(), 6.0),
            caption
                .trailingAnchor()
                .constraintEqualToAnchor_constant(&view.trailingAnchor(), -6.0),
        ]);
        self.setView(&view);
        self.setImageView(Some(&icon));
        self.setTextField(Some(&name));
        let _ = self.ivars().set(caption);
    }

    pub fn show(&self, item: &Rc<Item>) {
        let view = self.view();
        if let Some(tile) = view.downcast_ref::<TileView>() {
            *tile.ivars().item.borrow_mut() = Rc::downgrade(item);
        }
        if let Some(icon) = self.imageView() {
            icon.setImage(Some(&item.icon));
        }
        if let Some(name) = self.textField() {
            name.setStringValue(&ns(&item.name));
        }
        view.setToolTip(Some(&ns(&item.path)));
        let (text, color) = if item.is_running() {
            ("Running", NSColor::systemGreenColor())
        } else {
            let kind = match item.kind {
                Kind::Windows => "Windows",
                Kind::I386 => "32-bit",
                Kind::Intel => "Intel",
            };
            (kind, NSColor::secondaryLabelColor())
        };
        if let Some(caption) = self.ivars().get() {
            caption.setStringValue(&ns(text));
            caption.setTextColor(Some(&color));
        }
    }
}
