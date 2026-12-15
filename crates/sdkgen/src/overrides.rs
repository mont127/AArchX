//! tools/sdkgen/overrides: records in the database's own syntax that replace what the rules produce.  The
//! records are loaded once, by the sdkgen binary, and read from here by the layout checks (an `opaque` record
//! changes what a pointer to it means).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub struct Override {
    pub line: i32,
    pub scope: Option<String>,
    pub kind: String,
    pub f: Vec<String>,
    pub glob: bool,
    pub used: Cell<bool>,
}

thread_local! {
    static OVR: RefCell<Rc<Vec<Override>>> = RefCell::new(Rc::new(Vec::new()));
}

/// The loaded overrides.
pub fn ovr() -> Rc<Vec<Override>> {
    OVR.with(|o| Rc::clone(&o.borrow()))
}

pub fn set_ovr(v: Vec<Override>) {
    OVR.with(|o| *o.borrow_mut() = Rc::new(v));
}
