//! The JIT: guest basic blocks translated to native arm64, with the
//! interpreter as the fallback for anything it will not encode.
//!
//! ---- blocks and the cache ----
//! Blocks are keyed by jit_key(rip, mode32): the same guest address in 32- and
//! 64-bit mode is not the same code and must never share a cache entry, a
//! commpage mark or an invalidation mark.  A published block keeps 16 bytes per
//! instruction (rip, len, op) instead of the 96-byte X86Insn; only the few
//! instructions it still executes through the interpreter (slow calls) or
//! inspects in full (fault-flag producers) are copied into blk->kept.  Dropping
//! the decoded array matters: a GUI Wine process carried ~870 bytes of X86Insn
//! per block across 215k blocks, 180 MB of it.
//!
//! ---- register pinning ----
//! Pin class 3 keeps every guest GPR permanently in a host register (slot ==
//! guest register number): slots 0-7 in x21-x28 (callee-saved), 8-13 in x3-x8,
//! 14-15 in x1-x2 (caller-saved, spilled and reloaded around every C callout).
//! All blocks share that layout, so every transition is body-to-body: chaining
//! enters the callee's body directly, RAS entries are plain body pointers, and
//! no block boundary pays frame traffic.  xmm0-15 live in V16-V31 for the whole
//! body; only function entry/exit and C callouts touch memory.
//!
//! Class 3 also keeps guest rsp as guest_base + rsp - a host pointer, not a
//! value - so push/pop are single pre/post-indexed accesses and rsp-relative
//! addresses drop the base add.  Reads and writes of the rsp VALUE convert at
//! the accessors; spill/fill and fault recovery convert at the boundaries.
//! OCERZ_RSP_VALUE restores the old value-keeping class 3.  A read-modify-write
//! on an rsp-relative operand takes its address the same way.  It used to go to
//! the interpreter, which in MSVC-built code - locals addressed off rsp, and
//! lock or `[rsp]`, 0 as the memory barrier - made add, cmp and or on memory the
//! hottest interpreted forms on R.E.P.O.'s main thread.
//!
//! ---- addressing ----
//! Guest addresses reach the host through one of three maps (plain guest_base,
//! low_base below LOW_LIMIT, top_base above TOP_LO) plus the commpage, which in
//! identity-mapped dynamic mode cannot be mapped at its guest address at all.
//! Blocks that need them carry a per-block mark so unmarked blocks emit no
//! guards.  Bases with two or more accesses are hoisted into JMEMBASE/JMEMBASE2/
//! JMEMBASE3 (x30 is free inside a body: a guest RET pops its continuation from
//! the shadow and the epilogue restores the C return address from the frame),
//! with base + index<<scale kept in JMEMAUX and recomputed at the loop head.
//! The hoist signature is published so a chained predecessor with the same
//! signature enters past the reload.  Identity mapping needs none of this: every
//! pinned base already holds guest_base + base.
//!
//! ---- memory ordering ----
//! Ordered (x86-TSO) mode makes scalar accesses acquire/release - flags, locks
//! and atomics are scalar, a release scalar store orders every earlier vector
//! store, an acquire scalar load orders every later vector load.  Vector
//! accesses stay plain: programs do not synchronize through a 16-byte access
//! (x86 does not even make them atomic), and ordering them cost memcpy 3.3x and
//! fpvec 3.0x of Rosetta.  What that gives up is a vector load followed by a
//! scalar re-read of a seqlock counter observing newer data than the counter
//! covers, and two vector stores becoming visible out of order; OCERZ_TSO_VECTOR
//! =1 orders them too.  Measured 2026-09-05 on M2 Max; FEX ships the same
//! default.  The 8- and 4-byte forms are plain as well, though compilers do move
//! pointers and counters through xmm registers: a plain movq store after an
//! ordered scalar store can become visible first, and a plain movq load can be
//! satisfied after the scalar load that follows it, so a reader sees a published
//! counter newer than the data written before it - hundreds to over a thousand
//! times in three million handoffs in tests/dynamic/tso_narrow.c, where x86
//! never shows it.  OCERZ_TSO_NARROW=1 orders movd and movq, two instructions and no
//! barrier each (fmov and stlur, ldr and a one-byte ldapur), and =2 every vector
//! access of 8 bytes or fewer.  Neither is the default: the first took R.E.P.O.'s
//! main menu from 65 frames a second to 44, the second costs more again, and no
//! program is known to depend on either.  An ordered vector load is a plain load
//! followed by a one-byte ACQUIRE load of the same address: same-address reads
//! are coherent, so the copy sees a value at least as new as the vector and
//! everything after is ordered behind it - TSO's load ordering with no barrier,
//! where a dmb ishld waited for every outstanding miss (40-60 ns per access on a
//! 4 MB working set).
//!
//! Apple silicon faults an acquire/release access only when it crosses a 16-byte
//! granule, so the alignment guard tests exactly that; testing natural alignment
//! instead sent three quarters of memcpy's unaligned tail accesses down the slow
//! arm.  Faulting sites are hot-patched, and the out-of-line store arm picks
//! dmb ish + plain store when the block also does ordered loads (the drain is
//! cheap then: memcpy 0.31s vs 1.1s for release pieces) and release pieces
//! otherwise (store-only loops: memset 0.10s vs 0.5-1.0s).  An ordered access
//! carries no test by default: it is an ldapur or stlur, and the first time one
//! crosses a granule the fault handler patches that site into a branch to a
//! tested arm.  Only an instruction whose fault could not be patched carries
//! the test inline, and only that instruction; a second fault there marks the
//! whole block.  Testing every ordered access cost four instructions on each
//! load and store the Wine layout translates, and marking a whole block for
//! one fault put the test in front of every access of an unrolled Unity loop
//! that had one misaligned slot (OCERZ_ALIGN_TEST_ALL=1 tests every access).
//! A patched arm stands in for one instruction in the middle of an emitter's
//! sequence, so it saves the two registers it borrows on the host stack and
//! tests the granule with a bit test instead of the flags: a cmov keeps its
//! condition in JTF across the load, and an arm that borrowed JTF made a cmov
//! from a straddling address take the wrong side.
//!
//! With hardware TSO (ocerz_hwtso_on, src/cpu.c) the processor keeps the order
//! for every thread that runs translated code, so an ordered translation's loads
//! and stores, scalar and vector, are the plain forms (mem_plain_access_ok and
//! the helpers that ask it, hw_tso_ordered).  Its atomics are not: the plain
//! model is not "plain loads and stores" but "one observer", and it makes a
//! lock-prefixed instruction, xchg, cmpxchg, cmpxchg8b/16b and bts to memory a
//! load, an operation and a store, which the order alone does not make atomic.
//! Those still test !g_plain_mem and stay LSE atomics with acquire and release,
//! which also gives a locked instruction its full barrier, and so does mfence's
//! dmb.  A process therefore still retires its plain blocks when a second
//! observer appears; what it retires them to costs about what they did.  Such a
//! block is no use to a thread without the order, so its translation-cache key
//! says it was made for it (tc_key), and a thread that is refused the order
//! while the process has it retires every ordered block before it runs one
//! (ocerz_jit_hwtso_lost); the threads that have the order may finish the block
//! they are in.
//!
//! ---- flags ----
//! Flags are deferred: an instruction records {kind, size, dst, src} and the
//! flags are materialized only if something reads them.  On top of that sit
//! three fusions - NZCV forwarded from an adjacent producer across
//! NZCV-transparent gap instructions, value-based conditions taken straight from
//! a result register (cmp #0, or no compare at all for cbz/cbnz), and the comis
//! fusion, where a jcc/setcc/cmov re-derives its condition by redoing the fcmp.
//! Liveness reaches past the block: an exit's flags are dead if the successor,
//! decoded up to three blocks deep, overwrites them before reading them.  A
//! successor is read only as far as the instruction by which it has written
//! every flag, and its own exits are then not followed: nothing after that
//! instruction can make a flag live at its entry, so the answer is the one the
//! whole block and its successors would give, from about a fifth of the
//! decodes (OCERZ_NO_XLIVE_KILL=1 reads every successor to its end).  That
//! lookahead was a fifth of translation time, because every block branching to
//! an untranslated successor decoded it again, so answers are memoized by rip
//! and depth, and an entry counts only while no translation has been retired
//! since and the successor's first sixteen bytes are unchanged.
//! A static liveness pass and the emitters share the same predicates so they
//! cannot disagree about what is live.  The legality rules here are written in
//! blood: a gap may not write a register the producer read (a byte compare
//! through an index register the next instruction overwrites made the
//! NZCV-forwarding fallback re-load with the new index, and a loop spun forever),
//! and a gap's emission must touch only pinned registers (`cmp byte
//! [rdi+0x210],0 ; lea r15,[rsp+0x290] ; jne` branched on rsp and made Steam's
//! CEF browser copy an unengaged optional, 2026-09-06), so a gap is emitted into
//! a scratch buffer first and refused there rather than asserting after the
//! compare is already out.
//!
//! No ABI passes arithmetic flags across a return, but clang's outliner does:
//! a helper that ends in a compare and a ret hands its flags to a caller that
//! branches right after the call.  Treating every ret as killing the flags
//! painted every Wine window black (2026-09-05).  A pure flag producer
//! reaching a ret keeps its flags live; a tail whose last flag writer is
//! arithmetic (xor eax,eax; ret) returns a value, and keeps the dead seam.
//!
//! ---- SSE and FP ----
//! x86's NaN rule (result NaN -> quiet(a) if a is NaN, else quiet(b), else the
//! default NaN) differs from arm64's, so the hot path branches out of line to an
//! exact fixup arm emitted after the body.  FP batches take that further: a run
//! of arithmetic is checked once at its end rather than per instruction, with
//! the registers it overwrites checkpointed and the whole run replayed exactly
//! if the check fires.  A double batch's taint can ride past replayable
//! instructions to a ucomisd/comisd, which raises V for a NaN in either
//! operand's lane 0 and so detects for free; lanes still unverified at a
//! superblock side exit are checked in that exit's stub, off the hot path.
//! Scalar chains additionally keep lane 0 in a scratch V register (fixed-lane
//! mode gives four scratches to a self-looping block for its whole body) so a
//! loop-carried scalar chain never round-trips through the architectural
//! register.  A generated NaN kept arm64's sign until the exact arm was given an
//! off-chain copy of the operand the result overwrites (found by fp_loop_nan).
//!
//! All of that is what a processor without FPCR.AH needs.  With the bit set
//! (ocerz_afp, src/cpu.c) arm64's add, subtract, multiply, divide and square
//! root give x86's NaN results themselves as long as the x86 destination is the
//! first arm64 operand, which is how they were already emitted, so they go out
//! bare, and a batch made only of those, moves, shuffles, compares and stores
//! keeps its members' fast emission and drops its checkpoint, its checks, its
//! undo log and its replay arms.  In a packed loop the end-of-batch check was
//! three vector operations on top of the eight that did the work, and the four
//! vector pipelines were what bounded it: fpvec went from 1.06x of Rosetta's
//! time to 0.82x.  min and max were exact already, being a compare and a
//! select.  Fused multiply-add is not covered: its negated forms negate a NaN
//! operand where x86 returns it as it came, so a batch holding one keeps the
//! whole apparatus, and outside a batch it keeps its own check.
//!
//! An emitter that takes a memory operand reaches it through emit_mem_load_any
//! or emit_sse_mem_addr, never through the plain helpers alone.  The plain forms
//! need guest and host addresses to coincide, which the low shadow window of
//! the Wine mode breaks, so a plain-only emitter hands every memory form to the
//! interpreter there and nowhere else: Steam's webhelper interpreted pinsrw from
//! memory for 15% of its samples, and the same rule held back bsf/bsr, the wide
//! and three-operand multiplies, pmovzx from a word, pextr to memory and the
//! BMI sources.  gs- and fs-relative operands are formed in that mode too, with
//! Wine's `gs:[0x58]` redirect reading the TEB pointer at `gs:[0x30]` through the
//! same translation (OCERZ_NO_LOW_SEG restores the interpreter for them).
//!
//! That translation sits in front of every guest memory access in the Wine
//! mode, and in its general form it builds three 64-bit constants and tests
//! three ranges - the low window, the identity middle, the top strip with the
//! commpage in it - about twenty instructions for one load.  When the low
//! window's host base is a single run of bits above every low address, as the
//! usual 0x8000000000 is, an address below 12 GB becomes host with one orr
//! after a shift and a compare, and one between 12 GB and the top strip is
//! recognised as identity with two shifts and an add; only the top strip
//! takes the general form.  In the Wine layout that took memcpy from 6.1x of
//! Rosetta's time to 3.1x, a mixed workload from 3.0x to 1.65x and an
//! interpreter loop from 1.5x to 1.0x (OCERZ_NO_FAST_LOW_GUARD=1 keeps the
//! general form everywhere).  The top strip is not tested at all until an
//! access in the block faults there: arm64 cannot map anything at or above
//! TOP_LO, so its identity address faults, and the handler marks the block the
//! way it marks a commpage reader in identity mode, interprets the one
//! instruction and retires the block.  The retranslation then tests the
//! identity range with two shifts and an add and takes the general form out of
//! line at the end of the block.  A low address costs a shift, a compare, an
//! untaken branch and an orr, and an identity address the first three
//! (OCERZ_LOW_TOP_GUARD=1 tests the top strip in every block).  Stack accesses (push, pop, call, ret and rsp-relative operands) are
//! plain in this mode as in every other, after the translation instead of in
//! place of it; they used to take the ordered load and store
//! (OCERZ_TSO_STRICT=1 orders them everywhere).  Their translation is the stack
//! delta kept in x0 rather than the guard (emit_stack_delta), and a rip-relative
//! address, whose side of 12 GB is known when the block is translated, takes an
//! orr below it and nothing above it.  On xbench in the Wine layout these took
//! leafcall from 1.27 s to 0.65 s (Rosetta 0.62 s) and str from 0.84 s to 0.75 s.
//! In i386 code a dword ADC or SBB into a register loads its memory source
//! through the same guarded load as IMUL before reading CF. This keeps a WoW64
//! pixel loop from calling the interpreter once per pixel.
//! A 32-bit address is below 4 GB, so in 32-bit code every translation is the
//! orr alone, and esp-relative operands there are stack accesses as well: a
//! WoW64 loop of virtual calls into small frames spent most of its time in the
//! acquire loads and release stores of its stack slots, and went from 459 to
//! 163 ms (Rosetta 158).
//!
//! The integer SSE forms map almost one to one: widening multiplies and a
//! narrowing unzip for the high halves and pmaddubsw, saturating narrows for the
//! packs, uabd with three pairwise widening adds for psadbw, addp or an unzip
//! pair for the horizontal ops, ext against a zero register for the byte shifts
//! and palignr, and lane inserts for the immediate blends and pshuflw/hw.  A
//! shift by an xmm or m128 count clamps the 64-bit count to 64 and shifts by a
//! duplicated register, which reproduces x86's saturation: zero for the logical
//! shifts, the sign for the arithmetic ones.  cvtps2dq rounds with frinti, which
//! follows the FPCR mode that tracks MXCSR.RC, and then shares cvttps2dq's
//! conversion, whose lanes that are NaN or not below 2^31 take x86's
//! 0x80000000 where arm64 would saturate or give zero.  cvtps2pd and cvtpd2ps
//! are fcvtl and fcvtn, which quiet a signalling NaN and keep its payload and
//! round by the FPCR mode as x86 does; fcvtn also clears the upper half.  AES rounds use aese or
//! aesd against a zero key, then aesmc or aesimc, then the round key, because
//! arm64 adds the key before the substitution and x86 after it;
//! aeskeygenassist picks its words out of a zero-key aese with a table lookup.
//! crc32 is the arm64 crc32c of the same width, pclmulqdq is pmull.
//!
//! MMX instructions are translated too (emit_mmx): the eight registers live in
//! the cpu's mmx array, each instruction loads what it reads into a scratch
//! vector register with a d-sized load, which clears the upper half, runs the
//! 128-bit form of the operation and stores the low 64 bits back, so lanewise
//! operations need nothing more.  The others are arranged to land in the low
//! half: a high unpack is a low zip followed by the upper half, the packs join
//! both operands into one register before narrowing, pmulhw and pmulhuw keep
//! the odd halves of a widening multiply, and psadbw is uabd with three
//! pairwise widening adds as in SSE.  Each one leaves the x87 tag word full and
//! TOP at zero, as the interpreter does.  UnityPlayer's video decoder is written
//! in MMX, and as one slow-path call per instruction it was a few percent of
//! R.E.P.O.'s process; a loop of its moves and multiplies runs 9.8 times faster
//! translated (Rosetta is 2.7 times faster again, since every instruction here
//! goes through memory).  OCERZ_NO_JIT_MMX=1 interprets them again.
//!
//! ---- x87 ----
//! The x87 registers stay where src/x87.c keeps them, in the cpu struct: ST(i)
//! is fpr[(ftop + i) & 7] at x20 + 8p.  fcw, fsw, the abridged tag word, ftop
//! and the image bits fpr_x_ok are one aligned 8-byte word, which a run of
//! translated instructions loads once into X87S and every instruction that
//! changes it stores back.  TOP inside a run is the run's first TOP plus the
//! pushes and pops the translator counted, read from a halfword the previous run
//! left (jit_x87_top0) and checked against X87S by a predicted branch, so the
//! addresses never wait on X87S: every tag and image bit lands there, and as one
//! serial chain carried from run to run it set the pace of an x87 loop.  For the
//! same reason the run tracks what it knows of each register's tag and image
//! bit, and of C1, and emits no update that would change nothing; a register
//! whose image is known invalid is copied and exchanged without its image.
//! winbench's i686 double kernel went from 2160 to 1066 ms under Wine this way
//! (Rosetta 13050, Rosetta with rosettax87_jit 483).  It leaves exactly
//! what the interpreter leaves - values, TOP, tags, the valid 80-bit images and
//! their validity bits (cleared by every write, carried by FLD ST(i), FST ST(i),
//! FXCH and FCMOVcc), the condition codes and the exception flags - and before it
//! writes anything it hands the interpreter what it cannot do exactly: a NaN
//! anywhere, an infinite result, a product or quotient within 2^53 of the
//! subnormal range (an exact zero stays), an integer store out of range or from
//! a register whose exact image is valid, and every form it does not translate.
//!
//! fsw stays exact without reading FPSR, whose writes cost 15 ns each.  The
//! invalid, divide-by-zero, overflow and underflow flags can only come from
//! results the interpreter takes, and inexact is decided out of line, only
//! while PE is still clear, with error-free transformations: r - a and r - b
//! against the operands of a sum, a fused multiply-subtract for a product, a
//! quotient or a square root.  Precision control 24, which Direct3D 9 leaves on
//! its thread, is a test per operation and an out-of-line tail that rounds the
//! double's significand to 24 bits in integer arithmetic, as pc_round does.
//! Consecutive translated x87 instructions form a run with one guard, rounding
//! to nearest in the control word and in MXCSR (host FPCR follows MXCSR),
//! emitted only when something in the run rounds; FLDCW and FNINIT end a run.
//! Every exit from a run, the guard's or an instruction's, enters one call that
//! interprets from that instruction to the end of the run
//! (ocerz_jit_exec_run_at).  An fcmovcc right after fcomi(p) branches on that
//! compare's own flags.  FILD qword followed by FISTP qword, Delphi's
//! eight-byte Move(), stores the integer rebuilt from the image FILD just made,
//! so the copy is exact.  32-bit blocks take the same forms through
//! x87_inline_ok.  On xbench's x87 kernel, twenty-two x87 instructions an
//! element, 10,000 rounds took 1.15 s through the interpreter and take 0.16 s,
//! where Rosetta takes 0.73 s.  Keeping ST(i) in V registers across a run
//! instead, written through so that every exit stays exact, measured 6% slower,
//! so the values stay in memory.  OCERZ_NO_JIT_X87=1 interprets x87 again.
//!
//! ---- control flow ----
//! A block may run past a FORWARD conditional branch, continuing inline and
//! putting the taken side in an out-of-line chain stub (a superblock).  When the
//! compiler laid the rare path out inline the hot path is the taken edge
//! instead, and the loop fragments into a chain of blocks; such a branch is
//! probed - both sides count in the arena - and a clearly hotter taken side
//! retires the block, which retranslates with the jcc rewritten as its
//! complement.  The first window of a loop is often unlike its steady state, so
//! a verdict counts only when the next window repeats it, and the fourth window
//! decides regardless.  OCERZ_FLIP_JCC names branches to invert by hand.
//!
//! Edges are chained block to block, and a conditional branch may be retargeted
//! straight at its successor - but only when nothing the successor needs sits
//! between the branch and the chain tail.  A stub that replays lane-0 flushes,
//! an FP-batch check or the producer's flag record must stay on the path: a
//! scalar SSE result left in lane-0 scratch and a side exit chained past the
//! flush produced a singular view transform in Cocoa, and a stale flag
//! record handed to a successor (`cmp ebp,0xb ; jbe L` with `L: ja`) failed every
//! SQLite open in libcef.
//!
//! A guest CALL pushes its return address and also pushes {retaddr, host
//! continuation} onto a host-stack shadow and a return-address stack, then `bl`s
//! into the callee body, so the hardware return predictor matches the RAS and a
//! guest RET is a plain ret.  32-bit calls and rets do the same, their shadow
//! entries tagged JIT_KEY_M32 (m32_ras_ok).  Indirect jmp/call go through a per-site
//! direct-mapped cache of 32 {rip, body} pairs (16-aligned, so the lookup's ldp
//! is single-copy atomic) before falling into an inlined hash probe and finally
//! C.  In 32-bit code a ret, an indirect call and an indirect jmp take the same
//! cache, their target keyed with JIT_KEY_M32 as a 32-bit block's is, where they
//! all left for the dispatcher before; under WoW64 a vtable-call loop went from
//! 1321 to 464 ms and qsort from 634 to 163 ms.  Small straight-line callees ending in a plain ret are spliced into the
//! caller: the call becomes a push, the ret a compare against the known return
//! address, and a mismatch leaves at the ret's rip for the dispatcher to run the
//! real one.  Where a frame is pure register work the push's slot is provably
//! never read, so the push becomes a bare rsp -= 8 and matched push/pop pairs
//! become register renames - the loop-carried store-to-load chain of call-dense
//! code.  The renames borrow x16, x17 and x30 when no memory base is hoisted
//! into them, and every C call-out clobbers all three, so a renamed pop whose
//! push was followed by a call-out reads the slot the push still wrote instead.
//! That happens whenever an instruction between them falls back to C, and in the
//! low shadow window it happened to every spliced call nested inside another,
//! because the inline call and ret need identity addressing there and go
//! through the slow path: a leaf-call loop built at 0x200000000 summed garbage
//! that changed with every run.
//!
//! In that window the stack may live below 12 GB, where guest and host
//! addresses differ, so every stack fast path used to be off there, and every
//! spliced call and ret went out to C: xbench's leafcall took 2.75 s against
//! 0.16 s outside the window.  None of the return-address stack depends on the
//! memory mode, only the two guest-stack accesses do, so with the stack pointer
//! pinned as a pointer and a zero guest base (low_stack_fast), a call stores its
//! return address and a ret loads it through the same translation any other
//! low-window access takes, and the rest - the host shadow push, bl into the
//! callee's body, the compare and the plain ret - is what it is everywhere
//! else.  A spliced call's pushes and rets do the same, and its elided pushes
//! and matched rets never touched memory to begin with.  leafcall went to
//! 0.35 s and icall from 0.74 to 0.44 (0.39 outside the window).
//! OCERZ_NO_LOW_RAS and OCERZ_NO_LOW_SPLICE turn the two halves off.
//!
//! The block a direct call returns to is laid out at bl+4, in a reservation
//! inside the caller (cont_reserve, "Continuation placement"), so a return no
//! longer lands on a branch to it: fibn's time per call drops 8%, to Rosetta's,
//! and xbench str's 2-5% (M5).  Only code the translation cache does not keep
//! is placed so far.  Such a copy is one of several live blocks of its rip,
//! its body and its prologue are two ranges (blk_ranges), and retiring it
//! reopens the branch.
//!
//! ---- bridged calls ----
//! In native mode a guest call into a system library lands on a synthesized
//! stub, `mov r11d, <export id>` then `jmp qword [rip + slot]`, whose slot holds
//! the one trap address every export shares (vdylib.h).  Taken as an ordinary
//! indirect jump, that address has no translation: the block leaves, the run
//! loop finds the rip in the trap window, the interpreter's trap check hands it
//! to the bridge, and the return address comes back in through the dispatcher
//! with the host shadow stack abandoned, so the caller's own ret leaves once
//! more.  When a block ends in that pair and the slot holds the trap address as
//! the block is translated, the jump becomes a call to ocerz_vdylib_fastcall made
//! from inside the block, followed by the ret the export's own code would have
//! ended with.
//!
//! The emitted code loads the slot again and compares it with the trap address,
//! so a guest that rewrote its slot takes the plain indirect jump emitted right
//! after.  It also measures the host stack below the frame base and takes the
//! plain jump past 64 KB, because the native call now runs underneath the shadow
//! of every guest call still open, where the trap path ran it from the top of
//! the run loop.  Then every guest register is spilled, the helper performs the
//! crossing the trap would have performed, the registers are filled again, and a
//! zero answer runs the ret: the shadow's return address is compared with the
//! rip the crossing left, and a match returns into the caller's continuation
//! with a real ret, which keeps the return predictor aligned.  Any other answer
//! is the step code plus one and leaves through the epilogue.  The helper
//! answers zero only when the crossing returned the way a function does - rip
//! equal to the word just popped, rsp eight or sixteen higher - with no exit,
//! interrupt, suspension or interp_once pending and no translation retired
//! while it ran, since a retired continuation may be translated from bytes the
//! crossing just rewrote.  A delivered signal fails the first test.
//!
//! The Wine layout takes the same call.  The block asks of the stack what its
//! call and ret forms ask (low_stack_fast), the crossing reads the guest's
//! stack through the cpu, and the slot is read at its host address (ocerz_g2h).
//! Before that every crossing in a Wine process took the trap: 47 ns for a
//! getpid against 19.  OCERZ_NO_LOW_BRIDGE_FASTCALL=1 goes back.
//!
//! A host-stack RAS entry lives only until the next trip out of translated
//! code, because every exit resets sp to the frame base, and a return whose
//! entry was lost that way used to leave the frame through the epilogue: the
//! dispatcher, the prologue, and the reset discarding every remaining entry, so
//! the whole call chain then missed on its way up.  C++ engine code makes a call
//! every ten instructions and takes a trip every few hundred thousand blocks,
//! which put Adobe AIR's main thread at 36 million misses a second, one return
//! in seven.  A miss now stays in the body: the popped return address goes to
//! the same per-site cache and inline hash probe an indirect call uses, and only
//! an address no block answers to leaves the frame.  A pop that finds the
//! sentinel pair pushes it back first, since the saved frame registers sit right
//! above it.  Brawlhalla's translated throughput rose by a third; the kernels the
//! host RAS was built for (memcpy, str, leafcall, icall) measure the same.
//! OCERZ_PERFSTAT splits misses into an empty stack, a null entry and a
//! mismatched address and names the ret sites that miss most.  On R.E.P.O.'s
//! menu 183.6 of 184.1 million misses were the empty stack, which costs a cache
//! probe rather than a trip out.
//!
//! A chain is a b patched into the exiting block, and a b reaches 128 MB.  The
//! arena is 1 GB and filled front to back, so a caller translated late chains
//! to a callee translated early only if fewer than 128 MB of code came between
//! them; past that the patch was dropped and the edge left through the epilogue
//! on every execution.  That is the shape of a game: the engine's runtime
//! helpers are translated in the first minute and the script code that calls
//! them keeps being generated afterwards, so its hottest edges were exactly the
//! ones dropped.  A 256 KB veneer pool is carved out of the arena every 64 MB,
//! and a patch that does not reach is pointed at a veneer in the nearest pool
//! instead: ldr x15 from the literal that follows, br x15, which reaches
//! anything.  x15 is the computed-address temp, never live across a block edge.
//! Brawlhalla's main thread fell from a saturated core to 71%, while doing more
//! work per second than before.
//!
//! The same distance limit applies to an alignment hotpatch, which puts a
//! branch at the faulting access and a stub at the end of the arena.  When the
//! end is out of reach the stub goes into the nearest veneer pool instead, so
//! the patch never falls back to retranslating the block.  A store whose data
//! register is 31 is patched as well: in store and shift encodings that is the
//! zero register, and it is how a guest store of an immediate zero comes out.
//! Refusing both sent Discord's V8 through 5,391 retranslations in its first
//! ten seconds, most of them the same few stores; it now takes none.
//!
//! A first commpage or alignment fault in a block retires only that block, and
//! a block starting at the faulting instruction, through the predecessor lists
//! the branch-flip retire already trusts.  A range invalidation scans every
//! live block and every chain edge, about 140,000 blocks at Electron's startup,
//! and one per fault made retiring the largest cost on Discord's main thread.
//! A repeat fault still takes the range invalidation, which feeds the churn
//! accounting, and OCERZ_FAULT_INV_RANGE=1 restores it for the first fault too.
//!
//! OCERZ_FPS=1 counts frames: the block that begins at the Intel cache's
//! CGLFlushDrawable, or in native mode at its virtual stub, gets four
//! instructions at its head that increment a counter, and a thread prints the
//! rate to stderr once a second.  Native mode also counts -[NSOpenGLContext
//! flushBuffer], whose swap never reaches the stub (src/objcbridge.c).  The
//! guest sees nothing of it.  It is how a game's frame rate under ocerz is
//! measured when Steam's overlay counter, which relies on dyld interposing, is
//! not there.
//!
//! OCERZ_TRIPSTAT=1 counts the times translated code leaves to the dispatcher,
//! which ocerz_jit_step sees once each, and samples one in 64 of their guest
//! destinations; every ten seconds a thread prints trips per second and the
//! twenty commonest destinations with the state of the block at each.  At
//! Brawlhalla's menu it showed 6.6 million trips a second, ten destinations
//! making 92% of them.  It costs one atomic increment per trip.
//!
//! A memory access whose address is not a known stack slot pays a commpage
//! guard before it - the commpage lives elsewhere on the host, so the address
//! is compared against that range and redirected if it falls inside - and, in
//! ordered mode, a granule test before the ldapr or stlr, since those fault on
//! an access that crosses a granule.  For a rip-relative or absolute operand the
//! address is a constant of the translation, so both questions are answered
//! when the block is built: the guard is skipped or becomes the plain
//! redirect, and an aligned constant address goes straight to the ordered
//! load or store.  A global load or store costs four host words instead of
//! fourteen in plain mode and eighteen in ordered mode; it is the most common
//! form there is in compiled code.  The known-address note is set by the guard
//! and consumed by the very next ordered access, and building any other
//! effective address clears it, so it can never describe an address other than
//! the one just guarded.
//!
//! Eleven libSystem exports do not cross at all.  strlen, strnlen, strcmp,
//! strncmp, memcmp, bcmp, strchr, memchr, memcpy, memmove and memset are called
//! constantly, do very little, and cost several times their own work to reach
//! through a crossing, so src/leaf.s holds arm64 versions that read rdi, rsi and
//! rdx from the registers full pinning keeps them in and leave rax in its own
//! (ocerz_vdylib_leaf names the routine for an export id).  The block checks its
//! slot as before, branches to the routine with nothing spilled, pops the return
//! address and runs the same ret.  A routine that writes guest memory is only
//! used for lengths up to the limit the lookup gives, may decline in x9, and has
//! the retire count read before and after it, a change sending the return through
//! the dispatcher for the reason the helper's own check gives; any of the three
//! falls through to the ordinary fast call emitted next.  A fault inside a
//! routine is attributed to the branch that reached it (ocerz_leaf_site), so the
//! guest sees a fault at the stub with its registers exact, where a fault inside
//! a crossing ends the process.  The routines are reached through a copy made
//! at the start of the code arena, so the branch is a direct one.  In the Wine
//! layout the stub's block translates the pointers first and puts the guest's
//! back after, as cache mode's does below (LeafLow, leaf_low_native_ok), and
//! src/vm.c rebuilds rdi and rsi from where they wait when a fault or a
//! suspension finds the thread inside a routine (ocerz_leaf_guest_args):
//! strlen on short strings went from 8.3 to 0.84 times Rosetta's time there,
//! and memcpy onto a read-only page reaches the handler where it ended the
//! process.
//!
//! Cache mode uses the same routines from the other side.  There the guest's
//! strlen is Apple's x86 code, and when a block starts at the exported entry of
//! one of ten of those functions (ocerz_dyldapi_leaf_entry) the same call and
//! ret are emitted ahead of its first instruction, with the translation of the
//! x86 code following as what runs when the routine declines.  No length limit
//! applies, since what it would fall back to is slower at every length.  A
//! fault inside a routine is not delivered from there: src/vm.c makes the
//! routine decline, and the x86 code takes the same fault with every detail
//! right.  A block with a branch back to its own start is left alone, since
//! its lanes may be live where the call would leave.  In the Wine layout the
//! block translates the pointers first and puts the guest's back after
//! (LeafLow), for the routines that are told how far they may read; Wine-layout
//! memcpy went from 2.26 to 0.76 times Rosetta's time.
//! OCERZ_NO_LEAF_INPLACE=1 turns the routines off in both modes, and so do
//! OCERZ_BRIDGESTAT and OCERZ_BRIDGELOG, whose counts and lines come from the
//! crossing.
//!
//! XMM registers are spilled by contract rather than wholesale.  System V makes
//! every xmm register volatile across a call, so for an ordinary export only the
//! argument registers its signature reads are stored first and only the result
//! registers are loaded afterwards; the rest keep whatever the host left in
//! their pinned registers, which an x86 callee was equally free to leave.
//! __tlv_bootstrap and ___chkstk_darwin promise every register back, and so
//! does an export whose record gives no usable signature, and those store and
//! load all sixteen.  A crossing that leaves loads all sixteen from the cpu,
//! where a signal frame may have replaced them.  OCERZ_NO_BRIDGE_FASTCALL=1
//! keeps the trap path everywhere.  fork and vfork keep it always
//! (ocerz_vdylib_trap_only): the fork child starts without the parent's
//! translations, and a crossing made from inside a block would return into code
//! the child no longer has, so their stubs leave the block and trap from the
//! dispatcher, the way the fork syscall does.
//!
//! ---- invalidation ----
//! Every guest mmap/mprotect/munmap asks the JIT to drop code in a range.  A
//! global min/max cannot answer that under Wine, where the live set spans PE
//! images at 32-bit addresses and shared-cache dylibs at 0x7ff8_0000_0000, so a
//! region map (one slot per 4 MB, a bitmap of the 64 KB granules in it) answers
//! in constant time; it may say "maybe" after code is gone but never "no" while
//! it is present.  When it says "maybe", the blocks to look at come from a list
//! per 64 KB granule kept beside the granule counts, not from a walk over every
//! live block: Unity's Mono JIT writes code all through R.E.P.O.'s startup with
//! about 390,000 blocks live, and that walk plus rebuilding the live array on
//! every retirement were 30% of the game process; a retired block now leaves
//! the live array by swapping with the last one (OCERZ_INV_SCAN=1 walks every
//! block again).  Only the overlapping blocks are retired - dropping the whole
//! cache per flip made CEF startup a full retranslation storm.  Their code stays
//! allocated on a retired list, so a thread still inside runs to its next exit.
//! A 64 KB region whose translations keep being invalidated (a JS engine
//! W^X-flipping its code space) is run interpreted after a few hits, but not
//! permanently: module-load fixups also retire blocks a few times and then never
//! again, and a permanent blacklist left the hottest DLL code interpreting
//! forever, so a region quiet for CHURN_QUIET_NS is re-probed.
//!
//! Retired code is never reused in place, so code that keeps being regenerated
//! fills the arena: R.E.P.O.'s Mono JIT retranslates its way through the whole
//! 1 GB within two minutes, after which every new block used to run interpreted.
//! The game also crashed in Mono's metadata code in every run that filled the
//! arena while still loading, and a 512 KB arena reproduces the same kind of
//! damage in tests/dynamic/dlopen_cryptex.c whenever a translation overflows and
//! is followed by more translating; why an overflowing translation leaves the
//! translator in that state is not understood yet, so the arena is no longer
//! allowed to overflow.  When less than an eighth of it, at most 8 MB, is left,
//! the next translation miss flushes it instead: every block is retired, every
//! table that points into the arena (chains, return-address cells and slots,
//! site caches, veneer pools, the dispatch stubs, the code index) is emptied,
//! and translation starts again at the front.  The old code is neither unchained
//! nor pushed through the instruction cache, since nothing runs it again;
//! doing both over a full arena held every thread for a third of a second.  The
//! same flush runs when the return-address slots run out, which retranslation
//! also does, because only a flush gives them back.  No thread may still be
//! running translated code when that happens.  Each thread counts the
//! translated frames it is in and how many of them are parked in a syscall made
//! through the slow path, ocerz_jit_exec_one; any other slow-path call returns
//! soon enough to leave by a stop site, and parking every call cost R.E.P.O.'s
//! worker threads a tenth to a quarter of their busy time in atomics and
//! thread-local lookups.  The flusher bumps a generation, patches every stop
//! site so a running thread leaves at its next block edge (one cache line
//! synchronised per patched word), and waits until every thread's two counts are
//! equal; a thread that reaches the dispatcher meanwhile runs its next
//! instruction in the interpreter rather than waiting, so a collector that has
//! frozen a thread can still get round to resuming it.  A parked call that
//! returns into a newer generation goes back to its run loop rather than into
//! the arena: the slow path has already written the guest state to the cpu, so
//! that is the exit the block itself would have taken, and the call's result is
//! handed over with it.  A thread that cannot leave within 500 ms (one stopped
//! by thread_suspend while it spins, say) makes the flush give up and restore
//! the stop-site words it changed, and the next attempt waits two seconds; a
//! thread that is itself inside translated code never flushes.
//! OCERZ_NO_JIT_FLUSH=1 keeps the old behaviour.
//!
//! ---- faults and fork ----
//! A fault inside a block reconstructs the guest state from the host registers:
//! a push whose store faulted has already decremented rsp in its host register
//! (+8 repairs it), elided return-address slots are written back so the
//! interpreter can resume mid-frame, and the XMM pins are recovered from the
//! signal frame's NEON state because the memory copy is stale.  A fork child
//! inherits the parent's MAP_JIT arena, whose pages fault when executed, so the
//! child abandons the arena (rather than freeing it - the fork may have caught
//! the allocator mid-update) and builds a fresh one on its next step.
//!
//! ---- kept translations ----
//! Unless OCERZ_TCACHE=off, a translation is written to src/tcache.c's store,
//! and the next process to need the same key loads it instead of translating.
//! Code whose address is the same from run to run is kept under that address:
//! everything in a Wine process, whose low-shadow layout and fixed image bases
//! make it so, and otherwise the shared cache.  Code of a disk image - the main
//! program, its frameworks, a dylib or bundle loaded later - is kept under the
//! image and its offset in it instead, since the image sits at another slide
//! in the next process (see "image records" below).  Code anywhere else, a
//! JIT's, is not kept, and nothing at all is when the guest's own base is
//! chosen at random.  The code is emitted so that it can move: every value
//! that differs between processes (an ocerz function or global, the commpage
//! delta, the block's own JitBlock, an instruction or profile slot inside it,
//! a RAS slot, a return-address cell, an indirect-call cache table, the leaf
//! routines and the dispatch stub) is loaded by a fixed movz and three movk or
//! sits in a literal cell, and translate records where (TcReloc); a leaf call
//! and the dispatch-stub exit go through a register instead of a direct
//! branch.  A load
//! copies the code to the same address modulo 64, because the literal pool's
//! padding and a loop head's alignment are absolute, and fills every site from
//! the current process, allocating slots, cells and tables afresh.  A record
//! also names every guest byte range the translation read through jit_decode -
//! the block, the callees spliced into it, and the successors whose liveness it
//! relied on, which is why a recording translation decodes a successor itself
//! rather than trusting its entry_live, and why an xlive memo entry keeps the
//! ranges and a hash of the bytes it read, replaying them into the record when
//! it answers - and a hash of those bytes, which a load checks against guest
//! memory first.  The key adds
//! the memory model to jit_key, since a block translates differently once a
//! second thread makes loads ordered.  A translation made because the process
//! learned something (a flipped branch, the guard a commpage or alignment fault
//! asked for) is never answered from the store: a key that carries a mark, or
//! whose block was retired or invalidated, is translated again, and the new
//! record replaces the old.  OCERZ_TCACHE=verify translates everything anyway
//! and compares it with the record it would have loaded, counting a difference
//! in shape as a variant and any other as a bug; OCERZ_TCACHE=roundtrip writes
//! nothing, moves every translation to a fresh address, fills the original with
//! BRK, and reports a PC-relative reference that leaves the block or a
//! host-looking constant that no relocation covers.
//!
//! Image records.  The key of a disk image's block is OCERZ_TC_KEY_IMAGE over a
//! hash of the image's identity and the block's offset in it; the identity
//! (ocerz_dyld_image_ident) is the image's LC_UUID and span, or its path, size,
//! mtime and load commands when it has no UUID, so a rebuilt file keys afresh.
//! Such a translation also holds the image's own guest addresses - return
//! addresses, branch targets, what a rip-relative operand names, GOT slots - and
//! those move with it.  While one is recorded a64_mov_imm64 hands every value
//! inside the image to tc_img_imm, which builds it in the fixed movz-and-three-
//! movk shape, and a literal-pool cell holding one is noted as well, both as
//! TCR_IMG with the offset in the image; emit_const_lit and a rip-relative
//! operand always take the pool for such a value, because whether one needed
//! three parts was itself a matter of the slide.  The record keeps the bounds
//! the image had (img_lo, img_hi), and a load moves whatever else lies inside
//! them by the image's new slide (tc_rip): the decoded instructions (rip, a
//! rip-relative operand's address, a branch's target), the edges, the return
//! addresses of RAS cells, RAS slots and elided pushes, and the dependency
//! ranges, whose hash mixes in the offset in the image rather than the address.
//! A translation that names a guest address outside both the image and the
//! places that never move is not kept (tc_img_why: an edge, an instruction, a
//! dependency range, a return address, or a constant left in the code, which
//! would point into another slid image): two blocks of a python3 start, both in
//! the xcrun shim, and none of sqlite3's.  x86_64 images carry no text
//! relocations, so no guest immediate is an address inside a slid image, which
//! is what lets a value in the image's range be taken for one; in an image that
//! is never slid the move is zero anyway.  A warm `python3 -c pass` translated
//! 13.4k blocks of Python3 every launch and took 0.25 s; it now translates a few
//! dozen and takes 0.19 s.  OCERZ_NO_TCACHE_IMAGES=1 keeps image code out of the
//! store, and OCERZ_GUEST_SLIDE (src/mem.c) moves the images, which is how
//! verify checks image records at another slide; under verify an image record's
//! relocated instructions must match the fresh decode too.
//!
//! Ahead of time.  `ocerz -aot` (src/main.c, src/dyld.c) loads a program as for
//! a launch, maps and binds it and its dependencies, and hands ocerz_jit_aot
//! where the images' code is entered instead of jumping to the entry point:
//! every LC_FUNCTION_STARTS entry, every exported function, the entry point,
//! every case of a jump table LC_DATA_IN_CODE lists, and every pointer in a
//! __DATA segment that lands in a code section (vtables, callbacks, the
//! computed-goto table of Python's eval loop).  aot_walk translates each as the
//! dispatcher would, with no registers known and the x87 top at zero, and
//! follows its static successors inside the images' code sections: a direct
//! branch's target, the instruction after a call, and the fall-through of every
//! jcc, since a flipped superblock leaves through it at run time.  It stops at
//! indirect branches and returns.  A block that already has a record is decoded
//! for its successors rather than loaded.  Everything is walked twice, under the
//! plain memory model and again after ocerz_jit_require_ordered, because a
//! process keys its blocks by the model it runs under and goes ordered with its
//! second thread; and the walk stops once the store holds half of
//! OCERZ_TCACHE_MAX_MB, since a full store is emptied by the next process that
//! finds it so.  What a translation learns at run time (flips, profiles) is left
//! to the first real launch, which stores its learned blocks over the cold ones
//! as any launch does.  For python3 (xcrun shim, libxcrun, the two Python
//! executables and Python3.framework) -aot takes 1.4 s and 280 MB for 275k
//! blocks; the first launch afterwards finds 99.8% of the 13.7k image blocks it
//! asks for, and takes 0.27 s where a cold one takes 0.37 s and a warm one 0.22.
//!
//! The shared cache is not walked: a program's closure in it is 342 images and
//! 800k function starts, and ruby's and tclsh's interpreters live there, so
//! -aot took 0.04 s for either and the launch after it was nearly as slow as a
//! cold one (ruby 0.39 s, cold 0.47, warm 0.24; tclsh 0.27, 0.30, 0.12).  So
//! every launch notes the shared-cache blocks it loads or keeps (tc_prof_note)
//! in its program's profile (src/tcache.c, "profiles"), and -aot seeds the
//! profile's rips that lie in a code section of their cache image, with
//! nothing followed from them: a walk from ruby's 30k executed rips reached
//! 450k blocks, for 600 fewer misses.  Each is translated under the memory
//! models it ran under only, and when none ran ordered the ordered pass is
//! left out for the program's own code too.  A program the profiled runs
//! executed (python3's xcrun shim runs python3.9 and Python.app, ruby runs
//! uname) gets the same after it, in a process of its own (src/main.c).  With
//! the profile of one earlier run, in a store that run did not fill, the first
//! launch after -aot takes ruby 0.25 s, tclsh 0.12, python3 0.23 (0.33 with
//! -aot as it was, which never reached python3.9) and sqlite3 0.044 (0.069),
//! against warm 0.24, 0.12, 0.23 and 0.040; -aot itself takes 0.23 s and 100
//! MB of store for ruby or tclsh, 0.85 s and 217 MB for python3's three
//! programs, and 0.49 s and 160 MB for sqlite3, which took 0.89 s and 238 MB
//! walking the ordered model it never runs under.  OCERZ_NO_TCACHE_PROFILE=1
//! neither notes nor seeds.
//!
//! -aot of an executable alone left the code most programs run out: perl's
//! and ruby's interpreters are disk dylibs, and ruby opens a dozen bundles
//! (encodings, stringio, json) by dlopen, which no static walk finds.  So a
//! launch notes the disk images it loads, those dlopened included, in the
//! profile's .images (src/tcache.c), and -aot does them along with the named
//! images; with no record of any it does the program's static dependencies,
//! as -aot-deps always does.  The first launch after -aot then takes perl
//! 0.021 s (0.032 when -aot did the executable alone), ruby 0.163 (0.249),
//! tclsh 0.088 and sqlite3 0.033, against warm 0.019, 0.169, 0.086 and 0.032.
//! A launch also records its executable's path (.path), and -aot-all does
//! every program that has a profile: a new build of ocerz starts with an empty
//! store, whose launches were as slow as cold ones (perl 0.049 s, ruby 0.313,
//! tclsh 0.219, sqlite3 0.071) and after -aot-all are warm ones (0.021, 0.165,
//! 0.087, 0.034).  Doing those four took 1.6 s.
//!
//! Loading.  A record is copied into the arena, bound, and its own edges are
//! chained, all before its code is made visible to instruction fetch, by one
//! dc cvau / ic ivau sequence over both; only then is it published
//! (cache_insert).  Patching the older blocks that were waiting for it
//! (pending_drain) has to come later, since another thread may take such a
//! branch as soon as it is written, and a load nearly always does it: 92% of
//! the 41k loads of a python3 start patch at least one older block.  That word
//! changes from a branch to the dispatcher into a branch to the new block, two
//! unconditional Bs, which a core may fetch old or new while it changes and
//! which are both right, so its invalidation joins the next load's sequence,
//! or the next chain install, or happens the next time the dispatcher finds a
//! block, whichever comes first; a conditional branch patched by the drain is
//! still made visible at once.  Each load paid two barrier sequences and now
//! pays one: a warm python3 start spends 41.8 ms in tc_load where it spent
//! 44.4, and takes 210.6 ms where it took 214.7 (tclsh 116.5, was 120.4).
//! OCERZ_NO_TCACHE_FOLD=1 brings the two sequences back.  A loaded block and
//! its arrays (instruction offsets, decoded instructions, fault recipes, slow
//! and lane maps, push fixes, edges, profile slots) are one malloc (slab) rather
//! than a dozen: nothing grows a loaded block's arrays, shrink_edges leaves its
//! edges alone because there are only as many as it has, and freeing it frees
//! the one allocation and its predecessor list.  That took the same python3
//! start's tc_load from 44.7 ms to 41.6; OCERZ_NO_TCACHE_SLAB=1 allocates them
//! one by one.
//!
//! ---- i386 ----
//! 32-bit blocks are compiled from a whitelist of instructions (m32_inline_ok),
//! with no superblocks and 0x67/16-bit addressing left to the interpreter.
//! Effective addresses wrap at 2^32 before the host mapping is applied, and pin
//! class 2 (the 64-bit CALL/RET protocol) is never selected for them.
//!
//! A cmp or test, an inc or dec, or an add/sub then inc/dec, that ends a block
//! in a jcc fuses with it as in 64-bit code; the only difference is the
//! fall-through address, which wraps at 2^32 like EIP.  Unfused, every loop
//! branch wrote a flag record for the jcc to read back: `add eax, ebx ; dec
//! edi ; jnz` ran at 7.1 ns an iteration and runs at 0.4.
//!
//! The condition forwarding is on as well - NZCV from an adjacent producer, E,
//! NE, S and NS from a result register, a comis redone by fcmp - and so are the
//! mov+logic and add+inc pairs and mov sinking into a shift.  Forwarding is
//! only sound when the consumer is translated, since the producer then leaves
//! its flags in NZCV alone, so cc_consumer_inline_ok asks m32_inline_ok about a
//! 32-bit consumer: a cmov through 16-bit addressing is interpreted, and read a
//! stale record.  (So did a 64-bit cmov whose memory operand has a 0x67
//! prefix.)  After a fused pair the translate loop takes the pair's second
//! instruction as the latest flag producer; it went on naming the first, so
//! after `add ; inc` a jb or setb read the inc's record as an add's, in both
//! modes.  The FP batch and lane-0 machinery stays off in 32-bit blocks: the
//! differential has no SSE arithmetic corpus to hold it to.
//!
//! Shifts by cl are translated in 32-bit blocks too.  A masked count of 0
//! skips the shift there, leaving the register and the flags as they were, as
//! the interpreter does in 32-bit code (64-bit code writes the register back).
//! MMX is translated in 32-bit blocks as in 64-bit ones (emit_mmx): Bink's
//! video decoder and Feral's IndirectX use it in i386 code.
//! shld and shrd there also take a count in cl or a memory destination
//! (emit_shiftd32) when the flags are dead. With a dword register pair and a
//! constant count, EXTR produces the result and a live flag record keeps the
//! old destination, result and count. The fixed-point multiply in WoW64
//! Chocolate Doom returns through this path with its flags live.
//! In an m32 program an import stub's jump calls its export from inside the
//! block (emit_bridge_fastcall32), as a 64-bit one does through the bridge.
//!
//! An fs- or gs-relative operand adds the segment base to the wrapped address
//! without wrapping the sum, as ocerz_ea does, and then takes the same guard and
//! translation as any other operand.  32-bit Windows code reads `fs:[0]` for every
//! SEH frame it pushes and pops and `fs:[0x18]` and `fs:[0x2c]` for the TEB and its
//! TLS slots, and each of those was a slow call.  push and pop with a memory
//! operand are translated too, since `push dword fs:[0]` opens every frame.
//!
//! In the Wine layout a 32-bit stack slot always lies in the low window, so
//! push, pop, call, ret and leave reach it with low_base or'ed into the
//! zero-extended esp, with no range test (low_guard_fast_ok has checked that
//! orr can encode low_base).  They used to want guest_base in JGB, which that
//! layout does not keep, so in the one layout 32-bit code runs in every one of
//! them was a slow call: an SEH frame of two pushes cost 37 ns, now 9.
//!
//! Arithmetic on memory, xchg, xadd and cmpxchg go through emit_rmw_mem as in
//! 64-bit blocks: in ordered mode the locked and exchanging forms are LSE
//! atomics, and an access that is not naturally aligned leaves for the
//! interpreter out of line.  cmpxchg8b is a casal of EDX:EAX against ECX:EBX
//! that writes ZF into the materialized flags and EDX:EAX only on a mismatch,
//! and xchg between two registers goes through a scratch register.  A block
//! has room for 32 out-of-line arms; past that the slow call goes inline behind
//! a branch.  emit_rmw_mem used to give up there after emitting its atomic, so
//! the slow call emitted in its place performed an aligned access a second
//! time, and a misaligned one spun on the alignment branch, never patched.
//!
//! bt, bts, btr and btc on a register and bt on memory are emit_bt's, whose
//! 32-bit operand forms are those of 64-bit code; a register offset into memory
//! is sign-extended from its own size and added after the address wraps, as in
//! the interpreter.  bts, btr and btc on memory stay interpreted, in both modes.
//!
//! ---- bisection ----
//! OCERZ_INTERP_LO/HI and OCERZ_INTERP_RIP keep chosen ranges or addresses in
//! the interpreter, which is how a JIT miscompile is narrowed down;
//! OCERZ_CHAINCHECK validates every published jump target against the arena,
//! OCERZ_INVMAP_CHECK asserts the region map's one invariant, OCERZ_BTRACE
//! records block entries, and the OCERZ_UNSAFE_* knobs are measurement aids that
//! deliberately produce wrong state and must never be enabled outside a
//! benchmark.

#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use core::ffi::{c_char, c_void};
#[allow(unused_imports)]
use core::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicI64, AtomicIsize, AtomicU8, AtomicU16, AtomicU32, AtomicU64,
    AtomicUsize,
};

/// C `OcerzJitFaultInfo` (jit.h:28).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct JitFaultInfo {
    pub block_rip: u64,
    pub insn_rip: u64,
    pub host_word: u32,
    pub insn_index: i32,
    pub host_holds: [u8; 16],
    pub n_pinned: u8,
    pub pin_class: u8,
}

const _: () = {
    assert!(core::mem::offset_of!(JitFaultInfo, block_rip) == 0);
    assert!(core::mem::offset_of!(JitFaultInfo, insn_rip) == 8);
    assert!(core::mem::offset_of!(JitFaultInfo, host_word) == 16);
    assert!(core::mem::offset_of!(JitFaultInfo, insn_index) == 20);
    assert!(core::mem::offset_of!(JitFaultInfo, host_holds) == 24);
    assert!(core::mem::offset_of!(JitFaultInfo, n_pinned) == 40);
    assert!(core::mem::offset_of!(JitFaultInfo, pin_class) == 41);
    assert!(core::mem::size_of::<JitFaultInfo>() == 48);
    assert!(core::mem::align_of::<JitFaultInfo>() == 8);
};

impl Default for JitFaultInfo {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `OcerzJitAotStats` (jit.h:42).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct JitAotStats {
    pub blocks: u64,
    pub failed: u64,
    pub saved: u64,
    pub present: u64,
    pub profiled: u64,
    pub ms: u64,
    pub models: i32,
    pub full: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(JitAotStats, blocks) == 0);
    assert!(core::mem::offset_of!(JitAotStats, failed) == 8);
    assert!(core::mem::offset_of!(JitAotStats, saved) == 16);
    assert!(core::mem::offset_of!(JitAotStats, present) == 24);
    assert!(core::mem::offset_of!(JitAotStats, profiled) == 32);
    assert!(core::mem::offset_of!(JitAotStats, ms) == 40);
    assert!(core::mem::offset_of!(JitAotStats, models) == 48);
    assert!(core::mem::offset_of!(JitAotStats, full) == 52);
    assert!(core::mem::size_of::<JitAotStats>() == 56);
    assert!(core::mem::align_of::<JitAotStats>() == 8);
};

impl Default for JitAotStats {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `ocerz_jit_retire_epoch` (include/ocerz/jit.h).
pub fn jit_retire_epoch() -> u64 {
    JIT_RETIRE_COUNT.load(core::sync::atomic::Ordering::Acquire)
}

mod part1;
mod part2;
mod part3;
mod part4;
mod part5;
mod part6;
#[allow(unused_imports)]
pub use self::part1::*;
#[allow(unused_imports)]
pub use self::part2::*;
#[allow(unused_imports)]
pub use self::part3::*;
#[allow(unused_imports)]
pub use self::part4::*;
#[allow(unused_imports)]
pub use self::part5::*;
#[allow(unused_imports)]
pub use self::part6::*;
