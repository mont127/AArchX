//! Building the menu bar and the window: the library, the activity list and the bar below them.

use objc2::rc::Retained;
use objc2::runtime::{ProtocolObject, Sel};
use objc2::{AnyThread, ClassType, DefinedClass, MainThreadOnly, available, sel};
use objc2_app_kit::{
    NSBackingStoreType, NSBezelStyle, NSBorderType, NSBox, NSBoxType, NSButton, NSCollectionView,
    NSCollectionViewFlowLayout, NSColor, NSControl, NSControlSize, NSFont, NSFontWeightMedium, NSImage,
    NSLayoutAttribute, NSLayoutConstraintOrientation, NSLineBreakMode, NSMenu, NSMenuItem, NSPopUpButton, NSScrollView,
    NSSegmentSwitchTracking, NSSegmentedControl, NSStackView, NSTabView, NSTabViewItem, NSTabViewType, NSTableColumn,
    NSTableView, NSTableViewColumnAutoresizingStyle, NSTableViewStyle, NSToolbar, NSToolbarDisplayMode, NSToolbarItem,
    NSUserInterfaceLayoutOrientation, NSView, NSWindow, NSWindowStyleMask, NSWindowToolbarStyle,
};
use objc2_foundation::{NSArray, NSEdgeInsets, NSPoint, NSRect, NSSet, NSSize, NSString};

use crate::delegate::{AppDelegate, Ui};
use crate::layout::{activate, array_of, label, lay_out, small_font, state, unmask};
use crate::locate::find_crossover;
use crate::ns::{ns, setting_bool};
use crate::views::{DropArea, Tile};

impl AppDelegate {
    /// A menu item of the app's own, whose action comes to the delegate.
    pub fn own_item(&self, menu: &NSMenu, title: &str, action: Sel, key: &str) -> Retained<NSMenuItem> {
        let item = system_item(menu, title, action, key);
        // SAFETY: the delegate has every action given here and lives as long as the app.
        unsafe { item.setTarget(Some(self)) };
        item
    }

    pub fn build_menu(&self) {
        let mtm = self.mtm();
        let bar = NSMenu::new(mtm);
        let submenu = |menu: &NSMenu| {
            let item = NSMenuItem::new(mtm);
            bar.addItem(&item);
            item.setSubmenu(Some(menu));
        };
        let titled = |title: &str| NSMenu::initWithTitle(NSMenu::alloc(mtm), &ns(title));

        let app = NSMenu::new(mtm);
        system_item(&app, "About AArchX", sel!(orderFrontStandardAboutPanel:), "");
        app.addItem(&NSMenuItem::separatorItem(mtm));
        self.own_item(&app, "Check for Updates…", sel!(checkForUpdates:), "");
        self.own_item(&app, "Look for Updates Every Day", sel!(toggleUpdateCheck:), "");
        self.own_item(
            &app,
            "Install Updates Without Asking",
            sel!(toggleUpdateAutomatically:),
            "",
        );
        app.addItem(&NSMenuItem::separatorItem(mtm));
        system_item(&app, "Hide AArchX", sel!(hide:), "h");
        system_item(&app, "Quit AArchX", sel!(terminate:), "q");
        submenu(&app);

        let file = titled("File");
        system_item(&file, "Add to Library…", sel!(choose:), "o");
        system_item(&file, "Close Window", sel!(performClose:), "w");
        submenu(&file);

        let view = titled("View");
        self.own_item(&view, "Library", sel!(showLibrary:), "1");
        self.own_item(&view, "Activity", sel!(showActivity:), "2");
        submenu(&view);
        self.app().setMainMenu(Some(&bar));
    }

    pub fn build_window(&self) {
        let mtm = self.mtm();
        // SAFETY: a new window, which stays the delegate's when it closes (releasedWhenClosed below).
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                NSRect::new(NSPoint::ZERO, NSSize::new(720.0, 500.0)),
                NSWindowStyleMask::Titled
                    | NSWindowStyleMask::Closable
                    | NSWindowStyleMask::Miniaturizable
                    | NSWindowStyleMask::Resizable,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        window.setTitle(&ns("AArchX"));
        window.setMinSize(NSSize::new(520.0, 380.0));
        // SAFETY: the delegate owns the window.
        unsafe { window.setReleasedWhenClosed(false) };
        let main = ns("Main");
        window.setFrameAutosaveName(&main);
        if window.frameAutosaveName().is_empty() || !window.setFrameUsingName(&main) {
            window.center();
        }

        let tabs = NSTabView::new(mtm);
        tabs.setTabViewType(NSTabViewType::NoTabsNoBorder);
        unmask(&tabs);
        let grid = self.build_grid();
        let (area, empty_state) = self.build_library(&grid);
        let table = self.build_table();
        let scroll = NSScrollView::new(mtm);
        scroll.setDocumentView(Some(&table));
        scroll.setHasVerticalScroller(true);
        scroll.setBorderType(NSBorderType::NoBorder);
        for (name, view) in [("library", &*area as &NSView), ("activity", &scroll)] {
            let name = ns(name);
            // SAFETY: a tab's identifier may be any object.
            let tab = unsafe { NSTabViewItem::initWithIdentifier(NSTabViewItem::alloc(), Some(&name)) };
            tab.setView(Some(view));
            tabs.addTabViewItem(&tab);
        }

        let view_switch = self.build_view_switch();
        let native_box = self.build_mode_box(
            "Native mode",
            sel!(nativeChanged:),
            "Run Intel Mac programs against the Mac's own frameworks instead of Apple's Intel ones.",
            "Native",
        );
        let fex_box = self.build_mode_box(
            "FEX",
            sel!(fexChanged:),
            "Run Intel Mac programs' code on FEX-Emu's FEXCore instead of AArchX's own translator (experimental, macOS \
             14.4 or newer). 32-bit and Windows programs are not affected.",
            "FEX",
        );
        let wine_popup = NSPopUpButton::new(mtm);
        self.aim(&wine_popup, sel!(wineChanged:));
        wine_popup.setControlSize(NSControlSize::Small);
        wine_popup.setFont(Some(&small_font()));
        let crossover_button = self.button("CrossOver Bottles…", sel!(crossover:));
        crossover_button.setControlSize(NSControlSize::Small);
        crossover_button.setFont(Some(&small_font()));
        crossover_button.setToolTip(Some(&ns(
            "Choose which CrossOver bottles run under AArchX instead of Rosetta.",
        )));
        crossover_button.setHidden(find_crossover().is_none());
        let footer = label("", mtm);

        let ui = Ui {
            window,
            tabs,
            view_switch,
            grid,
            area,
            empty_state,
            table,
            native_box,
            fex_box,
            wine_popup,
            crossover_button,
            footer,
        };
        if self.ivars().ui.set(ui).is_err() {
            unreachable!("the window is built once");
        }
        self.finish_window();
    }

    /// The toolbar and the layout, which ask the delegate for the parts made before.
    fn finish_window(&self) {
        let (mtm, ui) = (self.mtm(), self.ui());
        let toolbar = NSToolbar::initWithIdentifier(NSToolbar::alloc(mtm), &ns("main"));
        toolbar.setDelegate(Some(ProtocolObject::from_ref(self)));
        toolbar.setDisplayMode(NSToolbarDisplayMode::IconOnly);
        if available!(macos = 13.0) {
            toolbar.setCenteredItemIdentifiers(&NSSet::from_slice(&[&*ns("view")]));
        }
        ui.window.setToolbar(Some(&toolbar));
        ui.window.setToolbarStyle(NSWindowToolbarStyle::Unified);

        let Some(root) = ui.window.contentView() else { return };
        root.addSubview(&ui.tabs);
        let line = NSBox::new(mtm);
        line.setBoxType(NSBoxType::Separator);
        unmask(&line);
        root.addSubview(&line);
        let bar = self.build_bottom_bar();
        root.addSubview(&bar);
        lay_out(
            &root,
            &[("tabs", &ui.tabs), ("line", &line), ("bar", &bar)],
            &[
                "H:|[tabs]|",
                "H:|[line]|",
                "H:|-14-[bar]-14-|",
                "V:|[tabs][line(1)]-8-[bar]-10-|",
            ],
        );
        self.update_footer();
    }

    /// Points a control's action at the delegate.
    pub fn aim(&self, control: &NSControl, action: Sel) {
        // SAFETY: the delegate has every action given here and lives as long as the app.
        unsafe {
            control.setTarget(Some(self));
            control.setAction(Some(action));
        }
    }

    pub fn button(&self, title: &str, action: Sel) -> Retained<NSButton> {
        // SAFETY: as in `aim`.
        unsafe { NSButton::buttonWithTitle_target_action(&ns(title), Some(self), Some(action), self.mtm()) }
    }

    pub fn checkbox(&self, title: &str, action: Sel) -> Retained<NSButton> {
        // SAFETY: as in `aim`.
        unsafe { NSButton::checkboxWithTitle_target_action(&ns(title), Some(self), Some(action), self.mtm()) }
    }

    fn build_mode_box(&self, title: &str, action: Sel, tip: &str, setting: &str) -> Retained<NSButton> {
        let mode = self.checkbox(title, action);
        mode.setToolTip(Some(&ns(tip)));
        mode.setState(state(setting_bool(setting)));
        mode.setFont(Some(&small_font()));
        mode.setControlSize(NSControlSize::Small);
        mode
    }

    fn build_grid(&self) -> Retained<NSCollectionView> {
        let mtm = self.mtm();
        let layout = NSCollectionViewFlowLayout::new(mtm);
        layout.setItemSize(NSSize::new(132.0, 136.0));
        layout.setMinimumInteritemSpacing(6.0);
        layout.setMinimumLineSpacing(10.0);
        layout.setSectionInset(NSEdgeInsets {
            top: 18.0,
            left: 18.0,
            bottom: 18.0,
            right: 18.0,
        });
        let grid = NSCollectionView::new(mtm);
        grid.setCollectionViewLayout(Some(&layout));
        grid.setDataSource(Some(ProtocolObject::from_ref(self)));
        grid.setDelegate(Some(ProtocolObject::from_ref(self)));
        grid.setSelectable(true);
        grid.setBackgroundColors(Some(&NSArray::from_retained_slice(&[NSColor::clearColor()])));
        // SAFETY: Tile is an NSCollectionViewItem.
        unsafe { grid.registerClass_forItemWithIdentifier(Some(Tile::class()), &ns("tile")) };
        grid
    }

    fn build_library(&self, grid: &NSCollectionView) -> (Retained<DropArea>, Retained<NSStackView>) {
        let mtm = self.mtm();
        let area = DropArea::new(mtm);
        let scroll = NSScrollView::new(mtm);
        scroll.setDocumentView(Some(grid));
        scroll.setHasVerticalScroller(true);
        scroll.setDrawsBackground(false);
        unmask(&scroll);
        area.addSubview(&scroll);

        let title = label("Drop an Intel app or a Windows program here", mtm);
        // SAFETY: a font weight constant.
        title.setFont(Some(&NSFont::systemFontOfSize_weight(15.0, unsafe {
            NSFontWeightMedium
        })));
        title.setTextColor(Some(&NSColor::secondaryLabelColor()));
        let sub = label(
            "It joins your library and runs under AArchX. Double-click it to run it again.",
            mtm,
        );
        sub.setFont(Some(&NSFont::systemFontOfSize(12.0)));
        sub.setTextColor(Some(&NSColor::tertiaryLabelColor()));
        let choose = self.button("Choose…", sel!(choose:));
        let empty = NSStackView::stackViewWithViews(&array_of(&[&title, &sub, &choose]), mtm);
        empty.setOrientation(NSUserInterfaceLayoutOrientation::Vertical);
        empty.setSpacing(8.0);
        empty.setCustomSpacing_afterView(16.0, &sub);
        unmask(&empty);
        area.addSubview(&empty);

        lay_out(&area, &[("scroll", &scroll)], &["H:|[scroll]|", "V:|[scroll]|"]);
        activate(&[
            empty.centerXAnchor().constraintEqualToAnchor(&area.centerXAnchor()),
            empty.centerYAnchor().constraintEqualToAnchor(&area.centerYAnchor()),
        ]);
        (area, empty)
    }

    fn build_table(&self) -> Retained<NSTableView> {
        let mtm = self.mtm();
        let table = NSTableView::new(mtm);
        table.setStyle(NSTableViewStyle::Plain);
        for (name, title, width) in [
            ("name", "Program", 220.0),
            ("status", "Status", 260.0),
            ("started", "Started", 90.0),
        ] {
            let column = NSTableColumn::initWithIdentifier(NSTableColumn::alloc(mtm), &ns(name));
            column.setTitle(&ns(title));
            column.setWidth(width);
            table.addTableColumn(&column);
        }
        table.setColumnAutoresizingStyle(NSTableViewColumnAutoresizingStyle::FirstColumnOnlyAutoresizingStyle);
        table.setRowHeight(24.0);
        // SAFETY: the delegate answers both protocols and the action, and lives as long as the app.
        unsafe {
            table.setDataSource(Some(ProtocolObject::from_ref(self)));
            table.setDelegate(Some(ProtocolObject::from_ref(self)));
            table.setTarget(Some(self));
            table.setDoubleAction(Some(sel!(openLog:)));
        }
        table.setUsesAlternatingRowBackgroundColors(true);
        let menu = NSMenu::new(mtm);
        self.own_item(&menu, "Show Log", sel!(openLog:), "");
        self.own_item(&menu, "Show in Finder", sel!(reveal:), "");
        self.own_item(&menu, "Run Again", sel!(runAgain:), "");
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        self.own_item(&menu, "Stop", sel!(stop:), "");
        // SAFETY: the table keeps the menu, whose items are the delegate's.
        unsafe { table.setMenu(Some(&menu)) };
        table
    }

    fn build_bottom_bar(&self) -> Retained<NSStackView> {
        let (mtm, ui) = (self.mtm(), self.ui());
        let wine_label = label("Windows programs:", mtm);
        wine_label.setTextColor(Some(&NSColor::secondaryLabelColor()));
        wine_label.setFont(Some(&small_font()));
        self.fill_wines();
        let gap = NSView::new(mtm);
        gap.setContentHuggingPriority_forOrientation(1.0, NSLayoutConstraintOrientation::Horizontal);
        let row = NSStackView::stackViewWithViews(
            &array_of(&[
                &ui.native_box,
                &ui.fex_box,
                &ui.crossover_button,
                &gap,
                &wine_label,
                &ui.wine_popup,
            ]),
            mtm,
        );
        row.setSpacing(8.0);
        ui.footer.setTextColor(Some(&NSColor::tertiaryLabelColor()));
        ui.footer.setFont(Some(&NSFont::systemFontOfSize(11.0)));
        ui.footer.setSelectable(true);
        ui.footer.setLineBreakMode(NSLineBreakMode::ByTruncatingMiddle);
        let bar = NSStackView::stackViewWithViews(&array_of(&[&row, &ui.footer]), mtm);
        bar.setOrientation(NSUserInterfaceLayoutOrientation::Vertical);
        bar.setAlignment(NSLayoutAttribute::Leading);
        bar.setSpacing(4.0);
        unmask(&bar);
        row.widthAnchor()
            .constraintEqualToAnchor(&bar.widthAnchor())
            .setActive(true);
        bar
    }

    fn build_view_switch(&self) -> Retained<NSSegmentedControl> {
        let labels = NSArray::from_retained_slice(&[ns("Library"), ns("Activity")]);
        // SAFETY: as in `aim`.
        let switch = unsafe {
            NSSegmentedControl::segmentedControlWithLabels_trackingMode_target_action(
                &labels,
                NSSegmentSwitchTracking::SelectOne,
                Some(self),
                Some(sel!(switchView:)),
                self.mtm(),
            )
        };
        switch.setSelectedSegment(0);
        switch
    }

    pub fn toolbar_item(&self, ident: &NSString) -> Retained<NSToolbarItem> {
        let mtm = self.mtm();
        let item = NSToolbarItem::initWithItemIdentifier(NSToolbarItem::alloc(mtm), ident);
        if ident.to_string() == "view" {
            item.setView(Some(&self.ui().view_switch));
            item.setLabel(&ns("View"));
            return item;
        }
        let tip = ns("Add to Library");
        let plus = NSImage::imageWithSystemSymbolName_accessibilityDescription(&ns("plus"), Some(&tip));
        let add = match plus {
            // SAFETY: as in `aim`.
            Some(plus) => unsafe {
                NSButton::buttonWithImage_target_action(&plus, Some(self), Some(sel!(choose:)), mtm)
            },
            None => self.button("+", sel!(choose:)),
        };
        // The style the app has always had; its replacement is macOS 14's.
        #[allow(deprecated)]
        add.setBezelStyle(NSBezelStyle::TexturedRounded);
        add.setToolTip(Some(&tip));
        item.setView(Some(&add));
        item.setLabel(&ns("Add"));
        item
    }
}

/// A menu item whose action goes along the responder chain.
fn system_item(menu: &NSMenu, title: &str, action: Sel, key: &str) -> Retained<NSMenuItem> {
    // SAFETY: an action of AppKit's or the delegate's that takes its sender.
    unsafe { menu.addItemWithTitle_action_keyEquivalent(&ns(title), Some(action), &ns(key)) }
}
