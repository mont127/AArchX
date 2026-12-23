//! The app's delegate: what the window's parts ask for and what they do.

use std::cell::{Cell, OnceCell, RefCell};
use std::ptr::NonNull;
use std::rc::Rc;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAlert, NSApplication, NSApplicationDelegate, NSButton, NSCollectionView, NSCollectionViewDataSource,
    NSCollectionViewDelegate, NSCollectionViewItem, NSColor, NSControlStateValueOn, NSControlTextEditingDelegate,
    NSIndexPathNSCollectionViewAdditions, NSLineBreakMode, NSMenu, NSMenuItem, NSMenuItemValidation, NSModalResponse,
    NSModalResponseOK, NSOpenPanel, NSPopUpButton, NSSegmentedControl, NSStackView, NSTabView, NSTableCellView,
    NSTableColumn, NSTableView, NSTableViewDataSource, NSTableViewDelegate, NSTextField, NSToolbar, NSToolbarDelegate,
    NSToolbarFlexibleSpaceItemIdentifier, NSToolbarItem, NSUserInterfaceItemIdentification, NSView, NSWindow,
    NSWorkspace, NSWorkspaceOpenConfiguration,
};
use objc2_foundation::{
    NSArray, NSDateFormatter, NSDateFormatterStyle, NSIndexPath, NSInteger, NSNotification, NSString, NSTimer, NSURL,
    NSUserDefaults,
};

use crate::crossover::{clear_own_quarantine, refresh_crossover};
use crate::dispatch::on_main_after;
use crate::layout::{activate, label, state, unmask};
use crate::locate::{WineBuild, find_crossover, find_ocerz, find_wines, is_exe, rosetta_cache_present};
use crate::macho::{Kind, program_kind};
use crate::ns::{
    display_name, exists, localized_standard_less, ns, set_setting_bool, setting_bool, setting_string, strip_ext,
    tilde_abbrev,
};
use crate::run::{Item, Run};
use crate::update::ocerz_version;
use crate::views::{DropArea, Tile};

/// The parts of the window something later asks for.
pub struct Ui {
    pub window: Retained<NSWindow>,
    pub tabs: Retained<NSTabView>,
    pub view_switch: Retained<NSSegmentedControl>,
    pub grid: Retained<NSCollectionView>,
    pub area: Retained<DropArea>,
    pub empty_state: Retained<NSStackView>,
    pub table: Retained<NSTableView>,
    pub native_box: Retained<NSButton>,
    pub fex_box: Retained<NSButton>,
    pub wine_popup: Retained<NSPopUpButton>,
    pub crossover_button: Retained<NSButton>,
    pub footer: Retained<NSTextField>,
}

#[derive(Default)]
pub struct State {
    pub ui: OnceCell<Ui>,
    pub wines: RefCell<Vec<WineBuild>>,
    /// Newest first.
    pub runs: RefCell<Vec<Rc<Run>>>,
    pub items: RefCell<Vec<Rc<Item>>>,
    /// A check or an install is under way.
    pub update_busy: Cell<bool>,
}

thread_local! {
    static SHARED: OnceCell<Retained<AppDelegate>> = const { OnceCell::new() };
}

define_class!(
    // SAFETY: NSObject may be subclassed freely, and the ivars are set before its init.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "AppDelegate"]
    #[ivars = State]
    pub struct AppDelegate;

    unsafe impl NSObjectProtocol for AppDelegate {}

    unsafe impl NSApplicationDelegate for AppDelegate {
        #[unsafe(method(applicationWillFinishLaunching:))]
        fn will_finish_launching(&self, _n: &NSNotification) {
            clear_own_quarantine();
            refresh_crossover();
            self.build_menu();
            self.build_window();
            self.load_library();
        }

        #[unsafe(method(applicationDidFinishLaunching:))]
        fn did_finish_launching(&self, _n: &NSNotification) {
            self.ui().window.makeKeyAndOrderFront(None);
            // The call that brings a program started from a terminal to the front as well.
            #[allow(deprecated)]
            self.app().activateIgnoringOtherApps(true);
            // once the window is up, and then every hour in case the app stays open for days
            on_main_after(3, || AppDelegate::shared().update_check_if_due());
            let hourly = RcBlock::new(|_: NonNull<NSTimer>| AppDelegate::shared().update_check_if_due());
            // SAFETY: the timer runs on this thread, the main one.
            unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(3600.0, true, &hourly) };
        }

        #[unsafe(method(applicationDidBecomeActive:))]
        fn did_become_active(&self, _n: &NSNotification) {
            if let Some(ui) = self.ivars().ui.get() {
                self.fill_wines();
                ui.crossover_button.setHidden(find_crossover().is_none());
            }
        }

        /// Open With and the Dock icon: each program is added and run.
        #[unsafe(method(application:openURLs:))]
        fn open_urls(&self, _app: &NSApplication, urls: &NSArray<NSURL>) {
            for path in urls.iter().filter(|u| u.isFileURL()).filter_map(|u| u.path()) {
                self.add_paths(&[path.to_string()], true);
            }
        }

        #[unsafe(method(applicationShouldTerminateAfterLastWindowClosed:))]
        fn terminate_after_last_window(&self, _app: &NSApplication) -> bool {
            true
        }
    }

    unsafe impl NSToolbarDelegate for AppDelegate {
        #[unsafe(method_id(toolbarDefaultItemIdentifiers:))]
        fn toolbar_default(&self, _toolbar: &NSToolbar) -> Retained<NSArray<NSString>> {
            self.toolbar_items()
        }

        #[unsafe(method_id(toolbarAllowedItemIdentifiers:))]
        fn toolbar_allowed(&self, _toolbar: &NSToolbar) -> Retained<NSArray<NSString>> {
            self.toolbar_items()
        }

        #[unsafe(method_id(toolbar:itemForItemIdentifier:willBeInsertedIntoToolbar:))]
        fn toolbar_item_for(
            &self,
            _toolbar: &NSToolbar,
            ident: &NSString,
            _inserted: bool,
        ) -> Option<Retained<NSToolbarItem>> {
            Some(self.toolbar_item(ident))
        }
    }

    unsafe impl NSCollectionViewDataSource for AppDelegate {
        #[unsafe(method(collectionView:numberOfItemsInSection:))]
        fn number_of_items(&self, _grid: &NSCollectionView, _section: NSInteger) -> NSInteger {
            self.ivars().items.borrow().len() as NSInteger
        }

        #[unsafe(method_id(collectionView:itemForRepresentedObjectAtIndexPath:))]
        fn item_at(&self, grid: &NSCollectionView, at: &NSIndexPath) -> Retained<NSCollectionViewItem> {
            let made = grid.makeItemWithIdentifier_forIndexPath(&ns("tile"), at);
            let index: NSInteger = at.item();
            let item = self.ivars().items.borrow().get(index as usize).cloned();
            if let (Some(tile), Some(item)) = (made.downcast_ref::<Tile>(), item) {
                tile.show(&item);
            }
            made
        }
    }

    unsafe impl NSCollectionViewDelegate for AppDelegate {}

    unsafe impl NSTableViewDataSource for AppDelegate {
        #[unsafe(method(numberOfRowsInTableView:))]
        fn number_of_rows(&self, _table: &NSTableView) -> NSInteger {
            self.ivars().runs.borrow().len() as NSInteger
        }
    }

    unsafe impl NSControlTextEditingDelegate for AppDelegate {}

    unsafe impl NSTableViewDelegate for AppDelegate {
        #[unsafe(method_id(tableView:viewForTableColumn:row:))]
        fn cell(
            &self,
            table: &NSTableView,
            column: Option<&NSTableColumn>,
            row: NSInteger,
        ) -> Option<Retained<NSView>> {
            self.cell_at(table, column, row)
        }
    }

    unsafe impl NSMenuItemValidation for AppDelegate {
        #[unsafe(method(validateMenuItem:))]
        fn validate(&self, item: &NSMenuItem) -> bool {
            self.validate_item(item)
        }
    }

    impl AppDelegate {
        #[unsafe(method(checkForUpdates:))]
        fn check_for_updates(&self, _sender: Option<&AnyObject>) {
            self.update_check(true);
        }

        #[unsafe(method(toggleUpdateCheck:))]
        fn toggle_update_check(&self, _sender: Option<&AnyObject>) {
            set_setting_bool("UpdateCheckOff", !setting_bool("UpdateCheckOff"));
        }

        #[unsafe(method(toggleUpdateAutomatically:))]
        fn toggle_update_automatically(&self, _sender: Option<&AnyObject>) {
            set_setting_bool("UpdateAutomatically", !setting_bool("UpdateAutomatically"));
        }

        #[unsafe(method(switchView:))]
        fn switch_view(&self, _sender: Option<&AnyObject>) {
            self.show_tab(self.ui().view_switch.selectedSegment());
        }

        #[unsafe(method(showLibrary:))]
        fn show_library(&self, _sender: Option<&AnyObject>) {
            self.show_tab(0);
        }

        #[unsafe(method(showActivity:))]
        fn show_activity(&self, _sender: Option<&AnyObject>) {
            self.show_tab(1);
        }

        #[unsafe(method(itemRun:))]
        fn item_run(&self, sender: &NSMenuItem) {
            self.with_item(sender, |d, item| d.run_item(item, false, false));
        }

        #[unsafe(method(itemRunNative:))]
        fn item_run_native(&self, sender: &NSMenuItem) {
            self.with_item(sender, |d, item| d.run_item(item, true, false));
        }

        #[unsafe(method(itemRunFex:))]
        fn item_run_fex(&self, sender: &NSMenuItem) {
            self.with_item(sender, |d, item| d.run_item(item, false, true));
        }

        #[unsafe(method(itemStop:))]
        fn item_stop(&self, sender: &NSMenuItem) {
            self.with_item(sender, |d, item| {
                let run = item.run.borrow().clone();
                if let Some(run) = run {
                    d.stop_run(&run);
                }
            });
        }

        #[unsafe(method(itemLog:))]
        fn item_log(&self, sender: &NSMenuItem) {
            self.with_item(sender, |_, item| {
                if let Some(run) = &*item.run.borrow() {
                    open_log_of(run);
                }
            });
        }

        #[unsafe(method(itemReveal:))]
        fn item_reveal(&self, sender: &NSMenuItem) {
            self.with_item(sender, |_, item| reveal_in_finder(&item.path));
        }

        #[unsafe(method(itemRemove:))]
        fn item_remove(&self, sender: &NSMenuItem) {
            self.with_item(sender, |d, item| {
                d.ivars().items.borrow_mut().retain(|i| !Rc::ptr_eq(i, item));
                d.save_library();
                d.reload_library();
            });
        }

        #[unsafe(method(wineChanged:))]
        fn wine_changed(&self, _sender: Option<&AnyObject>) {
            if let Some(wine) = self.chosen_wine() {
                // SAFETY: a string is a property list object.
                unsafe {
                    NSUserDefaults::standardUserDefaults().setObject_forKey(Some(&ns(&wine.wine)), &ns("Wine"));
                }
            }
        }

        #[unsafe(method(crossover:))]
        fn crossover(&self, _sender: Option<&AnyObject>) {
            self.show_bottles();
        }

        #[unsafe(method(bottleToggled:))]
        fn bottle_toggled(&self, sender: &NSButton) {
            self.toggle_bottle(sender);
        }

        #[unsafe(method(bottleNativeToggled:))]
        fn bottle_native_toggled(&self, sender: &NSButton) {
            self.toggle_bottle_native(sender);
        }

        #[unsafe(method(endSheet:))]
        fn end_sheet(&self, sender: &NSButton) {
            if let Some(sheet) = sender.window() {
                self.ui().window.endSheet(&sheet);
            }
        }

        #[unsafe(method(nativeChanged:))]
        fn native_changed(&self, _sender: Option<&AnyObject>) {
            set_setting_bool("Native", self.ui().native_box.state() == NSControlStateValueOn);
        }

        #[unsafe(method(fexChanged:))]
        fn fex_changed(&self, _sender: Option<&AnyObject>) {
            set_setting_bool("FEX", self.ui().fex_box.state() == NSControlStateValueOn);
        }

        #[unsafe(method(choose:))]
        fn choose(&self, _sender: Option<&AnyObject>) {
            self.choose_programs();
        }

        #[unsafe(method(openLog:))]
        fn open_log(&self, _sender: Option<&AnyObject>) {
            if let Some(run) = self.clicked_run() {
                open_log_of(&run);
            }
        }

        #[unsafe(method(reveal:))]
        fn reveal(&self, _sender: Option<&AnyObject>) {
            if let Some(run) = self.clicked_run() {
                reveal_in_finder(&run.launch.path);
            }
        }

        #[unsafe(method(runAgain:))]
        fn run_again(&self, _sender: Option<&AnyObject>) {
            let Some(run) = self.clicked_run() else { return };
            match self.item_for_path(&run.launch.path, false) {
                Some(item) => self.run_item(&item, false, false),
                None => {
                    self.run_path(&run.launch.path, false, false);
                }
            }
        }

        #[unsafe(method(stop:))]
        fn stop(&self, _sender: Option<&AnyObject>) {
            if let Some(run) = self.clicked_run() {
                self.stop_run(&run);
            }
        }
    }
);

fn reveal_in_finder(path: &str) {
    let url = NSURL::fileURLWithPath(&ns(path));
    NSWorkspace::sharedWorkspace().activateFileViewerSelectingURLs(&NSArray::from_retained_slice(&[url]));
}

fn open_log_of(run: &Run) {
    let log = NSURL::fileURLWithPath(&ns(&run.log));
    let workspace = NSWorkspace::sharedWorkspace();
    match workspace.URLForApplicationWithBundleIdentifier(&ns("com.apple.Console")) {
        Some(console) => workspace.openURLs_withApplicationAtURL_configuration_completionHandler(
            &NSArray::from_retained_slice(&[log]),
            &console,
            &NSWorkspaceOpenConfiguration::configuration(),
            None,
        ),
        None => {
            workspace.openURL(&log);
        }
    }
}

impl AppDelegate {
    /// Makes the app's one delegate.
    pub fn create(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(State::default());
        // SAFETY: NSObject's init.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        let first = SHARED.with(|s| s.set(this.clone()).is_ok());
        assert!(first, "the delegate is made once");
        this
    }

    /// The app's delegate, on the main thread.
    pub fn shared() -> Retained<Self> {
        SHARED.with(|s| s.get().expect("the main thread, after the delegate is made").clone())
    }

    pub fn app(&self) -> Retained<NSApplication> {
        NSApplication::sharedApplication(self.mtm())
    }

    pub fn ui(&self) -> &Ui {
        self.ivars().ui.get().expect("the window is built at launch")
    }

    fn toolbar_items(&self) -> Retained<NSArray<NSString>> {
        // SAFETY: an identifier constant.
        let space = unsafe { NSToolbarFlexibleSpaceItemIdentifier };
        NSArray::from_slice(&[&*ns("view"), space, &*ns("add")])
    }

    fn show_tab(&self, index: NSInteger) {
        let ui = self.ui();
        ui.view_switch.setSelectedSegment(index);
        ui.tabs.selectTabViewItemAtIndex(index);
    }

    pub fn anything_running(&self) -> bool {
        self.ivars().runs.borrow().iter().any(|r| r.is_running())
    }

    // ---- the library

    fn load_library(&self) {
        let saved = NSUserDefaults::standardUserDefaults().stringArrayForKey(&ns("Library"));
        for path in saved.iter().flat_map(|paths| paths.iter()) {
            self.item_for_path(&path.to_string(), true);
        }
        self.reload_library();
    }

    fn save_library(&self) {
        let paths: Vec<_> = self.ivars().items.borrow().iter().map(|i| ns(&i.path)).collect();
        // SAFETY: an array of strings is a property list object.
        unsafe {
            NSUserDefaults::standardUserDefaults()
                .setObject_forKey(Some(&NSArray::from_retained_slice(&paths)), &ns("Library"));
        }
    }

    fn reload_library(&self) {
        let empty = {
            let mut items = self.ivars().items.borrow_mut();
            items.sort_by(|a, b| localized_standard_less(&a.name, &b.name));
            items.is_empty()
        };
        let ui = self.ui();
        ui.grid.reloadData();
        ui.empty_state.setHidden(!empty);
        ui.area.set_empty(empty);
    }

    /// The library's entry for a path; with `create`, one is made for a program that exists and AArchX can run.
    /// Programs that went missing are dropped.
    fn item_for_path(&self, path: &str, create: bool) -> Option<Rc<Item>> {
        let known = self.ivars().items.borrow().iter().find(|i| i.path == path).cloned();
        if known.is_some() || !create || !exists(path) {
            return known;
        }
        let kind = program_kind(path).ok()?;
        let name = display_name(path);
        let item = Rc::new(Item {
            path: path.to_string(),
            name: if is_exe(&name) { strip_ext(&name) } else { name },
            kind,
            icon: NSWorkspace::sharedWorkspace().iconForFile(&ns(path)),
            run: RefCell::new(None),
        });
        self.ivars().items.borrow_mut().push(Rc::clone(&item));
        Some(item)
    }

    pub fn add_paths(&self, paths: &[String], run: bool) {
        for path in paths {
            if let Err(why) = program_kind(path) {
                self.tell(&format!("{} cannot run under AArchX", display_name(path)), why);
                continue;
            }
            let item = self.item_for_path(path, true);
            if let Some(item) = item.filter(|_| run) {
                self.run_item(&item, false, false);
            }
        }
        self.save_library();
        self.reload_library();
    }

    pub fn menu_for_item(&self, item: &Rc<Item>) -> Retained<NSMenu> {
        let mtm = self.mtm();
        let menu = NSMenu::new(mtm);
        let path = ns(&item.path);
        let add = |title: &str, action| {
            let entry = self.own_item(&menu, title, action, "");
            // SAFETY: `with_item` reads it back as the string it is.
            unsafe { entry.setRepresentedObject(Some(&path)) };
            entry
        };
        add("Run", sel!(itemRun:));
        if item.kind == Kind::Intel {
            add("Run in Native Mode", sel!(itemRunNative:));
            add("Run with FEX", sel!(itemRunFex:));
        }
        if item.is_running() {
            add("Stop", sel!(itemStop:));
        }
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        add("Show Last Log", sel!(itemLog:)).setEnabled(item.run.borrow().is_some());
        add("Show in Finder", sel!(itemReveal:));
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        add("Remove from Library", sel!(itemRemove:));
        menu.setAutoenablesItems(false);
        menu
    }

    /// Calls `f` with the library's item a tile's menu was made for.
    fn with_item(&self, sender: &NSMenuItem, f: impl FnOnce(&Self, &Rc<Item>)) {
        let path = sender.representedObject().and_then(|o| o.downcast::<NSString>().ok());
        if let Some(item) = path.and_then(|p| self.item_for_path(&p.to_string(), false)) {
            f(self, &item);
        }
    }

    // ---- settings in the bottom bar

    pub fn update_footer(&self) {
        let footer = &self.ui().footer;
        let Some(ocerz) = find_ocerz() else {
            footer.setStringValue(&ns(
                "ocerz was not found. Install it with: curl -fsSL https://mont127.github.io/AArchX/install.sh | sh",
            ));
            footer.setTextColor(Some(&NSColor::systemOrangeColor()));
            return;
        };
        let mut text = format!("{} · {}", ocerz_version(&ocerz), tilde_abbrev(&ocerz));
        if !rosetta_cache_present() {
            text.push_str(" · Rosetta is not installed, so Intel Mac programs run in native mode");
        }
        footer.setStringValue(&ns(&text));
    }

    pub fn fill_wines(&self) {
        let popup = &self.ui().wine_popup;
        let wines = find_wines();
        popup.removeAllItems();
        popup.setEnabled(!wines.is_empty());
        if wines.is_empty() {
            popup.addItemWithTitle(&ns("no Wine found"));
        }
        let chosen = setting_string("Wine");
        for build in &wines {
            popup.addItemWithTitle(&ns(&build.name));
            let last = popup.lastItem();
            if let Some(last) = &last {
                last.setToolTip(Some(&ns(&build.wine)));
            }
            if chosen.as_ref() == Some(&build.wine) {
                popup.selectItem(last.as_deref());
            }
        }
        *self.ivars().wines.borrow_mut() = wines;
    }

    pub fn chosen_wine(&self) -> Option<WineBuild> {
        let index = usize::try_from(self.ui().wine_popup.indexOfSelectedItem()).ok()?;
        self.ivars().wines.borrow().get(index).cloned()
    }

    fn choose_programs(&self) {
        let panel = NSOpenPanel::openPanel(self.mtm());
        panel.setCanChooseFiles(true);
        panel.setCanChooseDirectories(false);
        panel.setAllowsMultipleSelection(true);
        panel.setTreatsFilePackagesAsDirectories(false);
        panel.setDirectoryURL(Some(&NSURL::fileURLWithPath(&ns("/Applications"))));
        panel.setMessage(Some(&ns(
            "Add Intel apps and programs, or Windows programs, to the library",
        )));
        panel.setPrompt(Some(&ns("Add")));
        let chosen = panel.clone();
        let done = RcBlock::new(move |response: NSModalResponse| {
            if response == NSModalResponseOK {
                let paths: Vec<String> = chosen
                    .URLs()
                    .iter()
                    .filter_map(|u| u.path())
                    .map(|p| p.to_string())
                    .collect();
                AppDelegate::shared().add_paths(&paths, false);
            }
        });
        panel.beginSheetModalForWindow_completionHandler(&self.ui().window, &done);
    }

    /// An alert that waits for its answer.
    pub fn say(&self, message: &str, details: &str) {
        let alert = NSAlert::new(self.mtm());
        alert.setMessageText(&ns(message));
        alert.setInformativeText(&ns(details));
        alert.runModal();
    }

    /// An alert on the main window.
    pub fn tell(&self, title: &str, detail: &str) {
        self.tell_on(&self.ui().window, title, detail);
    }

    pub fn tell_on(&self, window: &NSWindow, title: &str, detail: &str) {
        let alert = NSAlert::new(self.mtm());
        alert.setMessageText(&ns(title));
        alert.setInformativeText(&ns(detail));
        alert.beginSheetModalForWindow_completionHandler(window, None);
    }

    // ---- the activity list

    fn clicked_run(&self) -> Option<Rc<Run>> {
        let row = usize::try_from(self.ui().table.clickedRow()).ok()?;
        self.ivars().runs.borrow().get(row).cloned()
    }

    fn validate_item(&self, item: &NSMenuItem) -> bool {
        let Some(action) = item.action() else { return true };
        if [
            sel!(choose:),
            sel!(performClose:),
            sel!(showLibrary:),
            sel!(showActivity:),
        ]
        .contains(&action)
        {
            return true;
        }
        if action == sel!(checkForUpdates:) {
            return !self.ivars().update_busy.get();
        }
        if action == sel!(toggleUpdateCheck:) {
            item.setState(state(!setting_bool("UpdateCheckOff")));
            return true;
        }
        if action == sel!(toggleUpdateAutomatically:) {
            item.setState(state(setting_bool("UpdateAutomatically")));
            return true;
        }
        self.clicked_run()
            .is_some_and(|run| action != sel!(stop:) || run.is_running())
    }

    fn cell_at(&self, table: &NSTableView, column: Option<&NSTableColumn>, row: NSInteger) -> Option<Retained<NSView>> {
        let run = self.ivars().runs.borrow().get(usize::try_from(row).ok()?).cloned()?;
        Some(Retained::into_super(self.cell_for(table, column?, &run)))
    }

    fn cell_for(&self, table: &NSTableView, column: &NSTableColumn, run: &Run) -> Retained<NSTableCellView> {
        let mtm = self.mtm();
        let ident = column.identifier();
        // SAFETY: the owner is only used for a nib's outlets, and no nib is registered.
        let made = unsafe { table.makeViewWithIdentifier_owner(&ident, Some(self)) };
        let cell = made
            .and_then(|v| v.downcast::<NSTableCellView>().ok())
            .unwrap_or_else(|| {
                let cell = NSTableCellView::new(mtm);
                cell.setIdentifier(Some(&ident));
                let text = label("", mtm);
                text.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
                unmask(&text);
                cell.addSubview(&text);
                // SAFETY: the cell keeps the field as its subview.
                unsafe { cell.setTextField(Some(&text)) };
                activate(&[
                    text.leadingAnchor()
                        .constraintEqualToAnchor_constant(&cell.leadingAnchor(), 4.0),
                    text.trailingAnchor()
                        .constraintEqualToAnchor_constant(&cell.trailingAnchor(), -4.0),
                    text.centerYAnchor().constraintEqualToAnchor(&cell.centerYAnchor()),
                ]);
                cell
            });
        let (value, tip, color) = match ident.to_string().as_str() {
            "name" => (ns(&run.launch.name), Some(ns(&run.launch.path)), NSColor::labelColor()),
            "status" => (ns(&run.status.borrow()), Some(ns(&run.log)), NSColor::labelColor()),
            _ => {
                let time = NSDateFormatter::localizedStringFromDate_dateStyle_timeStyle(
                    &run.started,
                    NSDateFormatterStyle::NoStyle,
                    NSDateFormatterStyle::ShortStyle,
                );
                (time, None, NSColor::secondaryLabelColor())
            }
        };
        // SAFETY: the field set above, or by an earlier call for a cell used again.
        if let Some(text) = unsafe { cell.textField() } {
            text.setStringValue(&value);
            text.setTextColor(Some(&color));
        }
        cell.setToolTip(tip.as_deref());
        cell
    }
}

/// Runs the app until it is quit.
pub fn main() {
    let mtm = MainThreadMarker::new().expect("main runs on the main thread");
    let app = NSApplication::sharedApplication(mtm);
    let delegate = AppDelegate::create(mtm);
    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    app.setActivationPolicy(objc2_app_kit::NSApplicationActivationPolicy::Regular);
    app.run();
}
