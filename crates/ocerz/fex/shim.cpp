/*
 * What src/fex.rs needs of FEXCore, as C functions.
 *
 * FEXCore is a C++ library whose frontend subclasses three of its interfaces and reads its thread structures, so this
 * much has to be C++.  It holds no policy: each function is one FEXCore operation, a FexView hands out pointers to
 * the parts of a thread's state src/fex.rs reads and writes, and everything FEXCore calls back goes to the FexHooks
 * it was given.  The one thing done here for its own sake is setjmp, which Rust cannot call.
 */
#include <FEXCore/Config/Config.h>
#include <FEXCore/Core/Context.h>
#include <FEXCore/Core/CoreState.h>
#include <FEXCore/Core/GuestAddressMap.h>
#include <FEXCore/Core/HostFeatures.h>
#include <FEXCore/Core/HostTimer.h>
#include <FEXCore/Core/SignalDelegator.h>
#include <FEXCore/Core/Thunks.h>
#include <FEXCore/Debug/InternalThreadState.h>
#include <FEXCore/HLE/SyscallHandler.h>
#include <FEXCore/IR/IR.h>
#include <FEXCore/Utils/ArchHelpers/Arm64.h>
#include <FEXCore/Utils/LogManager.h>
#include <FEXCore/Utils/LongJump.h>

#include <csetjmp>
#include <cstdlib>
#include <cstring>
#include <mutex>

using Thread = FEXCore::Core::InternalThreadState;
using Segment = FEXCore::Core::CPUState::gdt_segment;

extern "C" {

struct FexHooks {
    void (*message)(const char *text, bool error);
    void (*syscall)();
    void (*trap)();
    void (*bridge)();
    /* does not return */
    void (*fault)(uint32_t signal, uint32_t trap, uint32_t si_code, uint32_t err_code);
    /* whether the guest page holding an address may be read as code */
    bool (*is_code)(uint64_t address);
    /* guest code was translated from this range */
    void (*translated)(uint64_t start, uint64_t length);
    const uint8_t *trap_name;
    const uint8_t *bridge_name;
};

/* Pointers into one thread's structures, good for the thread's life. */
struct FexView {
    uint64_t *gregs;
    uint64_t *rip;
    uint64_t *fs_base;
    uint64_t *gs_base;
    uint32_t *mxcsr;
    uint16_t *fcw;
    uint64_t *callret_sp;
    void **callret_base;
    const uint64_t *in_syscall;
    const uint64_t *jit_guard;
    uint8_t *interrupt_page;
    uint64_t interrupt_size;
};

struct FexFeatures {
    bool aes, crc, sha, atomics, afp, rcpc, tso_imm9, pmull, cssc, fcma, flagm, flagm2, frintts, rpres, ecv, i8mm,
        dotprod, bf16;
    uint32_t cpus;
};

/* Which host registers translated code keeps the guest's in, and where a thread goes back to its loop. */
struct FexRegisters {
    const uint8_t *gprs;
    const uint8_t *fprs;
    uint32_t gpr_count;
    uint32_t fpr_count;
    uint64_t loop_top;
};
}

namespace {

FexHooks g_hooks;
FEXCore::Context::Context *g_ctx;

/* What a fault inside FEXCore's own synchronous-fault path calls (Pointers.SynchronousExceptionHandler). */
void sync_fault(FEXCore::Context::Context *, FEXCore::Core::CpuStateFrame *frame)
{
    const auto fault = frame->SynchronousFaultData;
    g_hooks.fault(fault.Signal, fault.TrapNo, fault.si_code, fault.err_code);
    abort();
}

class Syscalls final : public FEXCore::HLE::SyscallHandler {
public:
    void HandleSyscall(FEXCore::Core::CpuStateFrame *) override { g_hooks.syscall(); }

    FEXCore::HLE::ExecutableRangeInfo QueryGuestExecutableRange(Thread *, uint64_t address) override
    {
        constexpr uint64_t page = 0x1000;
        const bool code = g_hooks.is_code(address);
        return {address & ~(page - 1), code ? page : 0, code};
    }

    std::optional<FEXCore::ExecutableFileSectionInfo> LookupExecutableFileSection(Thread *, uint64_t) override
    {
        return std::nullopt;
    }

    void MarkGuestExecutableRange(Thread *, uint64_t start, uint64_t length) override
    {
        g_hooks.translated(start, length);
    }
};

class Thunks final : public FEXCore::ThunkHandler {
public:
    FEXCore::ThunkedFunction *LookupThunk(const FEXCore::IR::SHA256Sum &sum) override
    {
        if (memcmp(&sum, g_hooks.trap_name, sizeof sum) == 0)
            return [](void *) { g_hooks.trap(); };
        if (memcmp(&sum, g_hooks.bridge_name, sizeof sum) == 0)
            return [](void *) { g_hooks.bridge(); };
        return nullptr;
    }
};

class Signals final : public FEXCore::SignalDelegator {};

Syscalls g_syscalls;
Thunks g_thunks;
Signals g_signals;

} // namespace

extern "C" {

/* FEXCore's options are set as FEX's own frontends set them from the environment: FEX_<OPTION>=value for any option in
 * its table. */
void fexshim_init(const FexHooks *hooks)
{
    g_hooks = *hooks;
    LogMan::Throw::InstallHandler([](const char *m) { g_hooks.message(m, true); });
    LogMan::Msg::InstallHandler(
        [](LogMan::DebugLevels level, const char *m) { g_hooks.message(m, level <= LogMan::ERROR); });
    FEXCore::Config::Initialize();
    /* Apple's processors have no FEAT_RNG, and macOS programs use rdrand where CPUID offers it. */
    FEXCore::Config::Set(FEXCore::Config::CONFIG_SOFTWARERNG, "1");
    static const std::pair<const char *, FEXCore::Config::ConfigOption> options[] = {
#define OPT_BASE(type, group, enum, json, default) {"FEX_" #enum, FEXCore::Config::ConfigOption::CONFIG_##enum},
#include <FEXCore/Config/ConfigValues.inl>
    };
    for (const auto &[name, option] : options)
        if (const char *v = getenv(name))
            FEXCore::Config::Set(option, v);
    FEXCore::Config::Set(FEXCore::Config::CONFIG_IS64BIT_MODE, "1");
    FEXCore::Config::Set(FEXCore::Config::CONFIG_INTERPRETER_INSTALLED, "0");
}

void fexshim_guest_map(uint64_t low_limit, uint32_t low_shift, uint64_t top_lo, uint64_t top_hi, uint64_t top_base)
{
    FEXCore::GuestMap = {true, low_limit, low_shift, top_lo, top_hi, top_base};
}

void fexshim_timer(uint32_t mrs, bool isb, uint64_t offset_address, uint32_t numer, uint32_t denom)
{
    FEXCore::TSCTimer = {mrs, isb, offset_address, numer, denom};
}

/* Makes the process's context, in place of any it had; false if FEXCore does not start. */
bool fexshim_new_context(const FexFeatures *f)
{
    FEXCore::HostFeatures hf {};
    hf.DCacheLineLog2 = 4;
    hf.SupportsCacheMaintenanceOps = true;
    hf.SupportsAES = f->aes;
    hf.SupportsCRC = f->crc;
    hf.SupportsSHA = f->sha;
    hf.SupportsAtomics = f->atomics;
    hf.SupportsAFP = f->afp;
    hf.SupportsRCPC = f->rcpc;
    hf.SupportsTSOImm9 = f->tso_imm9;
    hf.SupportsPMULL_128Bit = f->pmull;
    hf.SupportsCSSC = f->cssc;
    hf.SupportsFCMA = f->fcma;
    hf.SupportsFlagM = f->flagm;
    hf.SupportsFlagM2 = f->flagm2;
    hf.SupportsFRINTTS = f->frintts;
    hf.SupportsRPRES = f->rpres;
    hf.SupportsECV = f->ecv;
    /* No WAITPKG: umwait and tpause deadlines are in TSC units, which the timer makes nanoseconds. */
    hf.SupportsWFXT = false;
    hf.SupportsI8MM = f->i8mm;
    hf.SupportsDotProd = f->dotprod;
    hf.SupportsBF16 = f->bf16;
    hf.SupportsCLZERO = true;
    hf.Supports3DNow = true;
    hf.SupportsAVX = true;
    hf.SupportsAES256 = f->aes;
    hf.SupportsPreserveAllABI = true;
    /* FEXCore sizes its per-CPU CPUID data (the brand string leaves 0x80000002-4, the hybrid flag) by the MIDRs it is
     * given, and indexes it by getcpu, which the macOS port answers 0.  macOS does not expose MIDR_EL1, so every core
     * is an Apple one of no part FEXCore names; with none listed, Wine's first brand-string query read past an empty
     * table. */
    hf.CPUMIDRs.assign(f->cpus, 0x61u << 24);
    hf.ProcessFeatures.HostType = FEXCore::HostFeatures::HostTypeEnum::Linux;
    hf.ProcessFeatures.Is64BitMode = 1;
    hf.ProcessFeatures.SupportsFaultFreeSynchronousFaults = 1;
    g_ctx = FEXCore::Context::Context::CreateNewContext(hf).release();
    g_ctx->SetSignalDelegator(&g_signals);
    g_ctx->SetSyscallHandler(&g_syscalls);
    g_ctx->SetThunkHandler(&g_thunks);
    g_ctx->EnableExitOnHLT();
    return g_ctx->InitCore();
}

/* A guest address that stands for code elsewhere, with the address in R11; `plain` leaves R11 as the guest had it. */
void fexshim_trampoline(uint64_t at, uint64_t target, bool plain)
{
    if (plain)
        g_ctx->AddPlainTrampolineIRHandler(at, target);
    else
        g_ctx->AddThunkTrampolineIRHandler(at, target);
}

/* A thread with macOS's 64-bit and 32-bit user code segments in `gdt`, its descriptor table. */
Thread *fexshim_create_thread(FexView *view, void *gdt, void *ldt, uint16_t cs, uint16_t cs32, uint16_t ss)
{
    using State = FEXCore::Core::CPUState;
    Thread *t = g_ctx->CreateThread();
    auto &S = t->CurrentFrame->State;
    S.segment_arrays[State::SEGMENT_ARRAY_INDEX_GDT] = (Segment *)gdt;
    S.segment_arrays[State::SEGMENT_ARRAY_INDEX_LDT] = (Segment *)ldt;
    S.cs_idx = cs;
    S.ss_idx = ss;
    auto *code = State::GetSegmentFromIndex(S, cs);
    State::SetGDTLimit(code, 0xF'FFFFU);
    code->L = 1;
    auto *code32 = State::GetSegmentFromIndex(S, cs32);
    State::SetGDTLimit(code32, 0xF'FFFFU);
    code32->D = 1;
    t->CurrentFrame->Pointers.SynchronousExceptionHandler = (uint64_t)&sync_fault;
    *view = {S.gregs, &S.rip, &S.fs_cached, &S.gs_cached, &S.mxcsr, &S.FCW, &S.callret_sp, &t->CallRetStackBase,
             &t->CurrentFrame->InSyscallInfo, (const uint64_t *)&t->JITGuardPage, t->InterruptFaultPage,
             sizeof t->InterruptFaultPage};
    return t;
}

void fexshim_destroy_thread(Thread *t)
{
    g_ctx->DestroyThread(t);
}

uint64_t fexshim_callret_size(void)
{
    return Thread::CALLRET_STACK_SIZE;
}

/* Runs the thread's guest code until fexshim_leave jumps back here (true) or FEXCore returns by itself (false).  The
 * jump passes only frames without destructors to run: FEXCore's dispatcher and callbacks, and src/fex.rs's hooks. */
bool fexshim_run(Thread *t, void *out, uint64_t out_size)
{
    if (out_size < sizeof(jmp_buf))
        abort();
    if (_setjmp(*(jmp_buf *)out) != 0)
        return true;
    g_ctx->ExecuteThread(t);
    return false;
}

void fexshim_leave(void *out)
{
    _longjmp(*(jmp_buf *)out, 1);
}

uint32_t fexshim_eflags(Thread *t)
{
    return g_ctx->ReconstructCompactedEFLAGS(t, false, nullptr, 0);
}

uint32_t fexshim_host_eflags(Thread *t, const uint64_t *gprs, uint64_t pstate)
{
    return g_ctx->ReconstructCompactedEFLAGS(t, true, gprs, pstate);
}

void fexshim_set_eflags(Thread *t, uint32_t flags)
{
    g_ctx->SetFlagsFromCompactedEFLAGS(t, flags);
}

void fexshim_xmm(Thread *t, __uint128_t *lo, __uint128_t *hi)
{
    g_ctx->ReconstructXMMRegisters(t, lo, hi);
}

void fexshim_set_xmm(Thread *t, const __uint128_t *lo, const __uint128_t *hi)
{
    g_ctx->SetXMMRegistersFromState(t, lo, hi);
}

/* The low half of a vector register, from a host register at a fault. */
void fexshim_set_sse(Thread *t, uint32_t reg, const __uint128_t *value)
{
    memcpy(&t->CurrentFrame->State.xmm.sse.data[reg][0], value, sizeof *value);
}

uint64_t fexshim_rip_at(Thread *t, uint64_t pc)
{
    return g_ctx->RestoreRIPFromHostPC(t, pc);
}

bool fexshim_in_code(Thread *t, uint64_t pc)
{
    return g_ctx->IsAddressInCodeBuffer(t, pc);
}

void fexshim_registers(FexRegisters *out)
{
    const auto &c = g_signals.GetConfig();
    *out = {c.SRAGPRMapping.data(), c.SRAFPRMapping.data(), c.SRAGPRCount, c.SRAFPRCount,
            c.AbsoluteLoopTopAddressFillSRA};
}

/* How many of FEXCore's lock sections the thread has open. */
uint64_t fexshim_sections(Thread *t)
{
    return t->CurrentFrame->State.DeferredSignalRefCount.Load();
}

/* Rewrites a misaligned ordered access; false if it is none, otherwise how far the pc moves. */
bool fexshim_unaligned(Thread *t, uint64_t pc, uint64_t *gprs, int32_t *moved)
{
    using namespace FEXCore::ArchHelpers::Arm64;
    const auto by = HandleUnalignedAccess(t, UnalignedHandlerType::HalfBarrier, pc, gprs);
    if (by)
        *moved = *by;
    return by.has_value();
}

/* Sends a compile that ran past its buffer back to its start, with a larger one. */
void fexshim_restart_compile(Thread *t, uint64_t *gprs, __uint128_t *fprs, uint64_t *pc)
{
    FEXCore::UncheckedLongJump::ManuallyLoadJumpBuf(t->RestartJump, t->JITGuardOverflowArgument, gprs, fprs, pc);
}

/* Drops a range's translations from the shared buffers, then, still holding FEXCore's invalidation lock, has `threads`
 * drop it from each thread. */
void fexshim_invalidate(uint64_t start, uint64_t length, void (*threads)(uint64_t, uint64_t))
{
    if (!g_ctx)
        return;
    std::scoped_lock lk(g_ctx->GetCodeInvalidationMutex());
    g_ctx->InvalidateCodeBuffersCodeRange(start, length);
    threads(start, length);
}

void fexshim_invalidate_thread(Thread *t, uint64_t start, uint64_t length)
{
    g_ctx->InvalidateThreadCachedCodeRange(t, start, length);
}

void fexshim_cpuid(uint32_t leaf, uint32_t subleaf, uint32_t *out)
{
    const auto r = g_ctx->RunCPUIDFunction(leaf, subleaf);
    out[0] = r.eax;
    out[1] = r.ebx;
    out[2] = r.ecx;
    out[3] = r.edx;
}

/* Whether this macOS has what -fex asks of it. */
int fexshim_macos_new_enough(void)
{
    if (__builtin_available(macOS 14.4, *))
        return 1;
    return 0;
}
}
