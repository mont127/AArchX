//! OpenCL on the Mac's own: a whole run through the specials with i386 arguments, on the GPU.  A cl_bitfield (device
//! type, memory flags, queue properties, map flags) takes two argument words.

use ocerz::m32_handle::m32_is_handle;

use crate::*;

pub fn test_opencl() {
    const CLD: u32 = DATA + 0x8000;
    const PLAT: u32 = CLD;
    const NUM: u32 = CLD + 4;
    const DEV: u32 = CLD + 8;
    const ERR: u32 = CLD + 12;
    const RETSZ: u32 = CLD + 16;
    const BUF: u32 = CLD + 0x20;
    const PROPS: u32 = CLD + 0x60;
    const SEEN: u32 = CLD + 0x70;
    const KEEP: u32 = CLD + 0x74;
    const SRC: u32 = CLD + 0x100;
    const SRCP: u32 = CLD + 0x200;
    const NAME: u32 = CLD + 0x210;
    const HOSTDATA: u32 = CLD + 0x240;
    const ARG: u32 = CLD + 0x260;
    const GLOBAL: u32 = CLD + 0x270;
    const EVENT: u32 = CLD + 0x274;
    const OUT: u32 = CLD + 0x280;
    const NOTIFY: u32 = CODE + 0x3d00;

    m32_wr(NUM, 0);
    check(
        "clGetPlatformIDs",
        call(c"_clGetPlatformIDs", &[1, PLAT, NUM]) == 0 && m32_rd(NUM) == 1 && m32_is_handle(m32_rd(PLAT)) != 0,
    );
    let plat = m32_rd(PLAT);
    call(
        c"_clGetPlatformInfo",
        &[plat, 0x0901 /* CL_PLATFORM_VERSION */, 64, BUF, RETSZ],
    );
    check(
        "clGetPlatformInfo's string, answered in place",
        str_at(BUF).starts_with(b"OpenCL ") && m32_rd(RETSZ) as usize == str_at(BUF).len() + 1,
    );
    check(
        "clGetDeviceIDs: a GPU",
        call(c"_clGetDeviceIDs", &[plat, 4 /* GPU */, 0, 1, DEV, NUM]) == 0 && m32_rd(NUM) == 1,
    );
    let dev = m32_rd(DEV);
    fill(BUF, 0, 16);
    let sizes = 0x1005; // CL_DEVICE_MAX_WORK_ITEM_SIZES
    call(c"_clGetDeviceInfo", &[dev, sizes, 12, BUF, RETSZ]);
    check(
        "a size_t array shrinks to the guest's words",
        m32_rd(RETSZ) == 12
            && m32_rd(BUF) != 0
            && m32_rd(BUF + 4) != 0
            && m32_rd(BUF + 8) != 0
            && m32_rd(BUF + 12) == 0,
    );
    call(c"_clGetDeviceInfo", &[dev, sizes, 0, 0, RETSZ]);
    check("... and its size, asked alone", m32_rd(RETSZ) == 12);
    call(
        c"_clGetDeviceInfo",
        &[dev, 0x1031 /* CL_DEVICE_PLATFORM */, 4, BUF, RETSZ],
    );
    check(
        "an object answer is the guest's handle",
        m32_rd(BUF) == plat && m32_rd(RETSZ) == 4,
    );

    put(PROPS, [0x1084u32 /* CL_CONTEXT_PLATFORM */, plat, 0]);
    m32_wr(ERR, 0x5555);
    let ctx = call(c"_clCreateContextFromType", &[PROPS, 4, 0, 0, 0, ERR]);
    check(
        "clCreateContextFromType with the platform property",
        ctx != 0 && m32_rd(ERR) == 0,
    );
    m32_wr(ERR, 0);
    m32_wr(KEEP, 0x7777);
    check(
        "no context of a type the Mac lacks, the error in the sixth word, not in user_data",
        call(c"_clCreateContextFromType", &[0, 8 /* ACCELERATOR */, 0, 0, KEEP, ERR]) == 0
            && m32_rd(ERR) as i32 == -1
            && m32_rd(KEEP) == 0x7777,
    );
    call(
        c"_clGetContextInfo",
        &[ctx, 0x1081 /* CL_CONTEXT_DEVICES */, 4, BUF, RETSZ],
    );
    check("clGetContextInfo's devices", m32_rd(BUF) == dev && m32_rd(RETSZ) == 4);
    call(
        c"_clGetContextInfo",
        &[ctx, 0x1082 /* CL_CONTEXT_PROPERTIES */, 12, BUF, RETSZ],
    );
    check(
        "clGetContextInfo's properties, the platform the guest's handle",
        m32_rd(BUF) == 0x1084 && m32_rd(BUF + 4) == plat && m32_rd(RETSZ) == 12,
    );
    let q = call(c"_clCreateCommandQueue", &[ctx, dev, 0, 0, ERR]);
    check("clCreateCommandQueue", q != 0 && m32_rd(ERR) == 0);

    put_str(
        SRC,
        "__kernel void add(__global int *a, int k) { a[get_global_id(0)] += k; }",
    );
    m32_wr(SRCP, SRC);
    let prog = call(c"_clCreateProgramWithSource", &[ctx, 1, SRCP, 0, ERR]);
    check("clCreateProgramWithSource", prog != 0 && m32_rd(ERR) == 0);
    // void notify(cl_program p, void *data) { *(cl_program *)data = p; }
    put_bytes(
        NOTIFY,
        &[0x8b, 0x44, 0x24, 0x08, 0x8b, 0x4c, 0x24, 0x04, 0x89, 0x08, 0xc3],
    );
    m32_wr(SEEN, 0);
    check(
        "clBuildProgram calls its callback with the program, on the guest's thread",
        call(c"_clBuildProgram", &[prog, 1, DEV, 0, NOTIFY, SEEN]) == 0 && m32_rd(SEEN) == prog,
    );
    put_str(NAME, "add");
    let k = call(c"_clCreateKernel", &[prog, NAME, ERR]);
    check("clCreateKernel", k != 0 && m32_rd(ERR) == 0);

    put(HOSTDATA, [1i32, 2, 3, 4]);
    let flags = 0x21; // READ_WRITE | COPY_HOST_PTR
    let mem = call(c"_clCreateBuffer", &[ctx, flags, 0, 16, HOSTDATA, ERR]);
    check("clCreateBuffer from guest memory", mem != 0 && m32_rd(ERR) == 0);
    m32_wr(ARG, mem);
    check(
        "a 4-byte cl_mem argument crosses as the host's 8",
        call(c"_clSetKernelArg", &[k, 0, 4, ARG]) == 0,
    );
    m32_wr(ARG + 4, 10);
    check(
        "an int argument stays 4 bytes",
        call(c"_clSetKernelArg", &[k, 1, 4, ARG + 4]) == 0,
    );
    m32_wr(GLOBAL, 4);
    m32_wr(EVENT, 0);
    check(
        "clEnqueueNDRangeKernel answers an event",
        call(c"_clEnqueueNDRangeKernel", &[q, k, 1, 0, GLOBAL, 0, 0, 0, EVENT]) == 0
            && m32_is_handle(m32_rd(EVENT)) != 0,
    );
    check("clWaitForEvents", call(c"_clWaitForEvents", &[1, EVENT]) == 0);
    let read = [q, mem, 1, 0, 16, OUT, 0, 0, 0];
    call(c"_clEnqueueReadBuffer", &read);
    check(
        "the kernel ran on the guest's numbers",
        m32_rd(OUT) == 11 && m32_rd(OUT + 12) == 14,
    );

    let map_flags = 3; // READ | WRITE
    let p = call(c"_clEnqueueMapBuffer", &[q, mem, 1, map_flags, 0, 0, 16, 0, 0, 0, ERR]);
    check(
        "a mapping the guest can reach, holding the buffer",
        p != 0 && u64::from(p) < M32_HANDLE_LO && m32_rd(ERR) == 0 && m32_rd(p) == 11 && m32_rd(p + 12) == 14,
    );
    if p != 0 {
        m32_wr(p, 100);
        check(
            "clEnqueueUnmapMemObject",
            call(c"_clEnqueueUnmapMemObject", &[q, mem, p, 0, 0, 0]) == 0,
        );
    }
    call(c"_clFinish", &[q]);
    call(c"_clEnqueueReadBuffer", &read);
    check(
        "what the guest wrote into the mapping is in the buffer",
        m32_rd(OUT) == 100,
    );
    call(
        c"_clGetKernelWorkGroupInfo",
        &[k, dev, 0x11b0 /* CL_KERNEL_WORK_GROUP_SIZE */, 4, BUF, RETSZ],
    );
    check(
        "clGetKernelWorkGroupInfo's size_t",
        m32_rd(BUF) > 0 && m32_rd(RETSZ) == 4,
    );
    call(c"_clGetMemObjectInfo", &[mem, 0x1102 /* CL_MEM_SIZE */, 4, BUF, RETSZ]);
    check("clGetMemObjectInfo's size", m32_rd(BUF) == 16 && m32_rd(RETSZ) == 4);
    check(
        "everything releases",
        call(c"_clReleaseEvent", &[m32_rd(EVENT)]) == 0
            && call(c"_clReleaseMemObject", &[mem]) == 0
            && call(c"_clReleaseKernel", &[k]) == 0
            && call(c"_clReleaseProgram", &[prog]) == 0
            && call(c"_clReleaseCommandQueue", &[q]) == 0
            && call(c"_clReleaseContext", &[ctx]) == 0,
    );
}
