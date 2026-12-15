//! Mach calls and records that the `mach2` crate does not declare.

use mach2::kern_return::kern_return_t;
use mach2::message::mach_msg_type_number_t;
use mach2::port::{mach_port_name_t, mach_port_t};

/// `MACH_PORT_TYPE_PORT_SET` (mach/port.h): `MACH_PORT_TYPE(MACH_PORT_RIGHT_PORT_SET)`.
pub const MACH_PORT_TYPE_PORT_SET: u32 = 1 << (3 + 16);

/// `mach_port_status_t` (mach/port.h).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct MachPortStatus {
    pub mps_pset: u32,
    pub mps_seqno: u32,
    pub mps_mscount: u32,
    pub mps_qlimit: u32,
    pub mps_msgcount: u32,
    pub mps_sorights: u32,
    pub mps_srights: i32,
    pub mps_pdrequest: i32,
    pub mps_nsrequest: i32,
    pub mps_flags: u32,
}

/// `MACH_PORT_RECEIVE_STATUS_COUNT` (mach/port.h).
pub const MACH_PORT_RECEIVE_STATUS_COUNT: mach_msg_type_number_t =
    (size_of::<MachPortStatus>() / size_of::<u32>()) as mach_msg_type_number_t;

unsafe extern "C" {
    /// `mach_port_names(3)`.
    pub fn mach_port_names(
        task: mach_port_t,
        names: *mut *mut mach_port_name_t,
        names_cnt: *mut mach_msg_type_number_t,
        types: *mut *mut u32,
        types_cnt: *mut mach_msg_type_number_t,
    ) -> kern_return_t;
    /// `mach_port_get_set_status(3)`.
    pub fn mach_port_get_set_status(
        task: mach_port_t,
        name: mach_port_name_t,
        members: *mut *mut mach_port_name_t,
        members_cnt: *mut mach_msg_type_number_t,
    ) -> kern_return_t;
}

/// `MACH_PORT_TYPE_RECEIVE` (mach/port.h): `MACH_PORT_TYPE(MACH_PORT_RIGHT_RECEIVE)`.
pub const MACH_PORT_TYPE_RECEIVE: u32 = 1 << (1 + 16);

unsafe extern "C" {
    /// `mach_port_peek(3)`.
    pub fn mach_port_peek(
        task: mach_port_t,
        name: mach_port_name_t,
        trailer_type: i32,
        seqnop: *mut u32,
        msg_sizep: *mut u32,
        msg_idp: *mut i32,
        trailer_infop: *mut u8,
        trailer_sizep: *mut mach_msg_type_number_t,
    ) -> kern_return_t;
}

unsafe extern "C" {
    /// `thread_suspend(3)`, which `mach2` deprecates for the token-based `thread_suspend2`; the C tree used it.
    pub fn thread_suspend(target_act: mach_port_t) -> kern_return_t;
    /// `thread_resume(3)`.
    pub fn thread_resume(target_act: mach_port_t) -> kern_return_t;
}

unsafe extern "C" {
    /// `mach_port_type(3)`.
    pub fn mach_port_type(task: mach_port_t, name: mach_port_t, ptype: *mut u32) -> kern_return_t;
}
