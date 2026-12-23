//! The CrossOver Bottles sheet: a box per bottle, ticked when it runs under AArchX the next time it starts.

use objc2::rc::Retained;
use objc2::{MainThreadOnly, sel};
use objc2_app_kit::{
    NSBackingStoreType, NSButton, NSControlSize, NSControlStateValueOn, NSFont, NSLayoutAttribute, NSScrollView,
    NSStackView, NSTextField, NSUserInterfaceItemIdentification, NSUserInterfaceLayoutOrientation, NSView, NSWindow,
    NSWindowStyleMask,
};
use objc2_foundation::{NSPoint, NSRect, NSSize};

use crate::crossover::{
    bottle_is_native, bottle_uses_aarchx, crossover_bottles, set_bottle_aarchx, set_launchers_aarchx,
    write_crossover_shims,
};
use crate::delegate::AppDelegate;
use crate::layout::{activate, array_of, label, lay_out, small_font, state, unmask};
use crate::locate::{find_ocerz, path_is_passing};
use crate::ns::{exists, join, list_dir, localized_standard_less, ns};
use crate::views::FlippedView;

fn is_on(button: &NSButton) -> bool {
    button.state() == NSControlStateValueOn
}

/// The cxbottle.conf a box stands for.
fn conf_of(button: &NSButton) -> String {
    button.identifier().map(|i| i.to_string()).unwrap_or_default()
}

/// The Native box beside a bottle's own: the other button of its row.
fn native_box_for(bottle: &NSButton) -> Option<Retained<NSButton>> {
    // SAFETY: the row that holds the box, read while it does.
    let views = unsafe { bottle.superview() }?.subviews();
    views
        .iter()
        .filter_map(|v| v.downcast::<NSButton>().ok())
        .find(|b| !std::ptr::eq(&**b, bottle))
}

impl AppDelegate {
    pub fn show_bottles(&self) {
        let Some(ocerz) = find_ocerz() else {
            self.tell(
                "ocerz was not found",
                "Install AArchX first, then switch bottles to it.",
            );
            return;
        };
        if path_is_passing(&ocerz) {
            self.tell(
                "Move AArchX to Applications first",
                "This copy is running from a disk image or a temporary place. A bottle switched to it would go back to \
                 Rosetta as soon as the copy is gone.",
            );
            return;
        }
        let dir = crossover_bottles();
        let mut bottles = list_dir(&dir);
        bottles.sort_by(|a, b| localized_standard_less(a, b));
        bottles.retain(|b| exists(&join(&join(&dir, b), "cxbottle.conf")));
        if bottles.is_empty() {
            self.tell(
                "CrossOver has no bottles yet",
                "Create a bottle in CrossOver, then come back here.",
            );
            return;
        }
        write_crossover_shims(&ocerz);
        let sheet = self.build_sheet(&dir, &bottles);
        self.ui().window.beginSheet_completionHandler(&sheet, None);
    }

    fn build_sheet(&self, dir: &str, bottles: &[String]) -> Retained<NSWindow> {
        let mtm = self.mtm();
        // SAFETY: a new window, which the sheet's parent keeps while it is shown (releasedWhenClosed below).
        let sheet = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                NSRect::new(NSPoint::ZERO, NSSize::new(420.0, 300.0)),
                NSWindowStyleMask::Titled,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        // SAFETY: references keep the sheet; closing it must not take one away.
        unsafe { sheet.setReleasedWhenClosed(false) };
        let title = label("CrossOver Bottles", mtm);
        title.setFont(Some(&NSFont::boldSystemFontOfSize(13.0)));
        let intro = NSTextField::wrappingLabelWithString(
            &ns(
                "Ticked bottles run their Windows programs under AArchX instead of Rosetta, started from CrossOver or \
                 from their launchers in ~/Applications/CrossOver as usual. Native runs the bottle's Wine against the \
                 Mac's own libraries instead of the Intel ones that come with Rosetta; fewer programs run that way. A \
                 change takes effect the next time the bottle starts, so quit its programs first. Unticking puts every \
                 file back as CrossOver wrote it.",
            ),
            mtm,
        );
        let boxes = NSStackView::new(mtm);
        boxes.setOrientation(NSUserInterfaceLayoutOrientation::Vertical);
        boxes.setAlignment(NSLayoutAttribute::Leading);
        for bottle in bottles {
            boxes.addArrangedSubview(&self.bottle_row(dir, bottle));
        }
        let scroll = NSScrollView::new(mtm);
        let list = FlippedView::new(mtm);
        unmask(&list);
        unmask(&boxes);
        list.addSubview(&boxes);
        scroll.setDocumentView(Some(&list));
        scroll.setHasVerticalScroller(true);
        scroll.setDrawsBackground(false);
        let done = self.button("Done", sel!(endSheet:));
        done.setKeyEquivalent(&ns("\r"));

        let root = sheet.contentView().unwrap_or_else(|| NSView::new(mtm));
        let views: [(&str, &NSView); 4] = [
            ("title", &title),
            ("intro", &intro),
            ("scroll", &scroll),
            ("done", &done),
        ];
        for (_, view) in views {
            unmask(view);
            root.addSubview(view);
        }
        lay_out(
            &root,
            &views,
            &[
                "H:|-20-[title]-20-|",
                "H:|-20-[intro]-20-|",
                "H:|-20-[scroll]-20-|",
                "H:[done]-20-|",
                "V:|-20-[title]-8-[intro]-14-[scroll(>=120)]-14-[done]-20-|",
            ],
        );
        let clip = scroll.contentView();
        activate(&[
            list.topAnchor().constraintEqualToAnchor(&clip.topAnchor()),
            list.leadingAnchor().constraintEqualToAnchor(&clip.leadingAnchor()),
            list.widthAnchor().constraintEqualToAnchor(&clip.widthAnchor()),
            boxes.topAnchor().constraintEqualToAnchor(&list.topAnchor()),
            boxes.leadingAnchor().constraintEqualToAnchor(&list.leadingAnchor()),
            boxes.bottomAnchor().constraintEqualToAnchor(&list.bottomAnchor()),
        ]);
        sheet
    }

    fn bottle_row(&self, dir: &str, bottle: &str) -> Retained<NSStackView> {
        let conf = join(&join(dir, bottle), "cxbottle.conf");
        let switched = bottle_uses_aarchx(&conf);
        if switched {
            set_launchers_aarchx(bottle, true);
        }
        let own = self.checkbox(bottle, sel!(bottleToggled:));
        own.setIdentifier(Some(&ns(&conf)));
        own.setState(state(switched));
        let native = self.checkbox("Native", sel!(bottleNativeToggled:));
        native.setIdentifier(Some(&ns(&conf)));
        native.setControlSize(NSControlSize::Small);
        native.setFont(Some(&small_font()));
        native.setToolTip(Some(&ns(
            "Run this bottle's Wine in native mode: against the Mac's own libraries, with no need of Rosetta's.",
        )));
        native.setEnabled(switched);
        native.setState(state(bottle_is_native(&conf)));
        let row = NSStackView::stackViewWithViews(&array_of(&[&own, &native]), self.mtm());
        row.setOrientation(NSUserInterfaceLayoutOrientation::Horizontal);
        row.setSpacing(14.0);
        row
    }

    pub fn toggle_bottle_native(&self, native: &NSButton) {
        let on = is_on(native);
        if set_bottle_aarchx(&conf_of(native), true, on) {
            return;
        }
        native.setState(state(!on));
        if let Some(sheet) = native.window() {
            self.tell_on(
                &sheet,
                "The bottle was not changed",
                "Its cxbottle.conf could not be written.",
            );
        }
    }

    pub fn toggle_bottle(&self, own: &NSButton) {
        let on = is_on(own);
        let bottle = own.title().to_string();
        let native = native_box_for(own);
        let wants_native = native.as_deref().is_some_and(is_on);
        let why = if !set_bottle_aarchx(&conf_of(own), on, on && wants_native) {
            own.setState(state(!on));
            Some("Its cxbottle.conf already sets [Wine] BinPath to something else, or could not be written.")
        } else if set_launchers_aarchx(&bottle, on) {
            None
        } else if on {
            Some(
                "The bottle runs under AArchX, but some of its launchers in ~/Applications/CrossOver could not be \
                 changed, so they still start it under Rosetta.",
            )
        } else {
            Some("Some of its launchers in ~/Applications/CrossOver could not be put back.")
        };
        if let Some(native) = native {
            native.setEnabled(is_on(own));
        }
        if let (Some(why), Some(sheet)) = (why, own.window()) {
            self.tell_on(&sheet, &format!("{bottle} was not fully changed"), why);
        }
    }
}
