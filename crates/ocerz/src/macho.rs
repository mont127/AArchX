//! Mach-O structures the loader and the dynamic linker read (mach-o/loader.h).

/// `struct mach_header_64`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct MachHeader64 {
    pub magic: u32,
    pub cputype: i32,
    pub cpusubtype: i32,
    pub filetype: u32,
    pub ncmds: u32,
    pub sizeofcmds: u32,
    pub flags: u32,
    pub reserved: u32,
}

/// `struct mach_header`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct MachHeader {
    pub magic: u32,
    pub cputype: i32,
    pub cpusubtype: i32,
    pub filetype: u32,
    pub ncmds: u32,
    pub sizeofcmds: u32,
    pub flags: u32,
}
