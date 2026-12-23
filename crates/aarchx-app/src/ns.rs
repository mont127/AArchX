//! Small wrappers over Foundation's string, path and file calls, so that the rest of the app reads like the
//! Objective-C it was ported from and keeps Foundation's exact semantics for paths and text.

use objc2::rc::Retained;
use objc2_foundation::{
    NSCharacterSet, NSFileManager, NSHomeDirectory, NSString, NSUTF8StringEncoding, NSUserDefaults,
};

pub fn ns(s: &str) -> Retained<NSString> {
    NSString::from_str(s)
}

pub fn home() -> String {
    NSHomeDirectory().to_string()
}

pub fn fm() -> Retained<NSFileManager> {
    NSFileManager::defaultManager()
}

pub fn exists(path: &str) -> bool {
    fm().fileExistsAtPath(&ns(path))
}

pub fn is_executable(path: &str) -> bool {
    fm().isExecutableFileAtPath(&ns(path))
}

/// `(exists, is a directory)`.
pub fn exists_dir(path: &str) -> (bool, bool) {
    let mut dir = objc2::runtime::Bool::NO;
    // SAFETY: `dir` is a live local for the length of the call.
    let there = unsafe { fm().fileExistsAtPath_isDirectory(&ns(path), &mut dir) };
    (there, dir.as_bool())
}

pub fn display_name(path: &str) -> String {
    fm().displayNameAtPath(&ns(path)).to_string()
}

pub fn move_item(from: &str, to: &str) -> bool {
    fm().moveItemAtPath_toPath_error(&ns(from), &ns(to)).is_ok()
}

pub fn remove_item(path: &str) -> bool {
    fm().removeItemAtPath_error(&ns(path)).is_ok()
}

pub fn create_dir(path: &str, intermediates: bool) -> bool {
    // SAFETY: no attributes are given.
    unsafe { fm().createDirectoryAtPath_withIntermediateDirectories_attributes_error(&ns(path), intermediates, None) }
        .is_ok()
}

pub fn list_dir(path: &str) -> Vec<String> {
    match fm().contentsOfDirectoryAtPath_error(&ns(path)) {
        Ok(a) => a.iter().map(|s| s.to_string()).collect(),
        Err(_) => Vec::new(),
    }
}

/// `[NSString stringWithContentsOfFile:encoding:NSUTF8StringEncoding error:nil]`.
pub fn read_text(path: &str) -> Option<String> {
    NSString::stringWithContentsOfFile_encoding_error(&ns(path), NSUTF8StringEncoding)
        .ok()
        .map(|s| s.to_string())
}

/// `[text writeToFile:path atomically:YES encoding:NSUTF8StringEncoding error:nil]`.
pub fn write_text(path: &str, text: &str) -> bool {
    ns(text)
        .writeToFile_atomically_encoding_error(&ns(path), true, NSUTF8StringEncoding)
        .is_ok()
}

/// `chmod`, which is what `setAttributes:@{NSFilePosixPermissions: mode}` came to.
pub fn set_mode(path: &str, mode: u32) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).is_ok()
}

pub fn path_ext(p: &str) -> String {
    ns(p).pathExtension().to_string()
}

pub fn last_comp(p: &str) -> String {
    ns(p).lastPathComponent().to_string()
}

pub fn dir_of(p: &str) -> String {
    ns(p).stringByDeletingLastPathComponent().to_string()
}

pub fn strip_ext(p: &str) -> String {
    ns(p).stringByDeletingPathExtension().to_string()
}

pub fn join(a: &str, b: &str) -> String {
    ns(a).stringByAppendingPathComponent(&ns(b)).to_string()
}

pub fn resolve_symlinks(p: &str) -> String {
    ns(p).stringByResolvingSymlinksInPath().to_string()
}

pub fn tilde_abbrev(p: &str) -> String {
    ns(p).stringByAbbreviatingWithTildeInPath().to_string()
}

pub fn tilde_expand(p: &str) -> String {
    ns(p).stringByExpandingTildeInPath().to_string()
}

pub fn trim_whitespace(s: &str) -> String {
    ns(s)
        .stringByTrimmingCharactersInSet(&NSCharacterSet::whitespaceCharacterSet())
        .to_string()
}

pub fn trim_whitespace_newlines(s: &str) -> String {
    ns(s)
        .stringByTrimmingCharactersInSet(&NSCharacterSet::whitespaceAndNewlineCharacterSet())
        .to_string()
}

/// `-integerValue`: the leading integer of a string, else 0.
pub fn integer_value(s: &str) -> isize {
    ns(s).integerValue()
}

pub fn localized_standard_less(a: &str, b: &str) -> std::cmp::Ordering {
    use objc2_foundation::NSComparisonResult;
    let r = ns(a).localizedStandardCompare(&ns(b));
    if r == NSComparisonResult::Ascending {
        std::cmp::Ordering::Less
    } else if r == NSComparisonResult::Descending {
        std::cmp::Ordering::Greater
    } else {
        std::cmp::Ordering::Equal
    }
}

// ---- the app's settings (NSUserDefaults; "-Key value" arguments on the command line count as well)

pub fn setting_string(key: &str) -> Option<String> {
    NSUserDefaults::standardUserDefaults()
        .stringForKey(&ns(key))
        .map(|s| s.to_string())
}

pub fn setting_bool(key: &str) -> bool {
    NSUserDefaults::standardUserDefaults().boolForKey(&ns(key))
}

pub fn set_setting_bool(key: &str, value: bool) {
    NSUserDefaults::standardUserDefaults().setBool_forKey(value, &ns(key));
}
