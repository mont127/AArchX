/*
 * The audio effects macOS ships, started and run over a moment of sound.  They live in AudioDSP.component, a bundle
 * on disk.  Its weak C++ imports are libAudioDSPCore's, a library of the shared cache that nothing before it links, and
 * were all left null (src/dyld.c, resolve_import): each pointer the bundle keeps for them must hold what dlsym finds.
 */
#include <AudioToolbox/AudioToolbox.h>
#include <dlfcn.h>
#include <mach-o/dyld.h>
#include <mach-o/loader.h>
#include <math.h>
#include <stdio.h>
#include <string.h>

static float g_in[512], g_out[2][512];

static OSStatus source(void *ref, AudioUnitRenderActionFlags *flags, const AudioTimeStamp *at, UInt32 bus, UInt32 n,
                       AudioBufferList *list)
{
    (void)ref; (void)flags; (void)at; (void)bus;
    for (UInt32 b = 0; b < list->mNumberBuffers; b++)
        for (UInt32 i = 0; i < n; i++)
            ((float *)list->mBuffers[b].mData)[i] = g_in[i & 511];
    return noErr;
}

/* the sound's level after the effect, or -1 where a call fails */
static double run(AudioComponent c)
{
    AudioUnit u;
    if (AudioComponentInstanceNew(c, &u))
        return -1;
    AURenderCallbackStruct cb = { source, NULL };
    AudioUnitSetProperty(u, kAudioUnitProperty_SetRenderCallback, kAudioUnitScope_Input, 0, &cb, sizeof cb);
    double level = AudioUnitInitialize(u) ? -1 : 0;
    AudioTimeStamp at = { .mFlags = kAudioTimeStampSampleTimeValid };
    for (int k = 0; k < 4 && level >= 0; k++, at.mSampleTime += 512) {
        struct { AudioBufferList list; AudioBuffer second; } out;
        out.list.mNumberBuffers = 2;
        for (int b = 0; b < 2; b++)
            out.list.mBuffers[b] = (AudioBuffer){ 1, sizeof g_out[b], g_out[b] };
        AudioUnitRenderActionFlags flags = 0;
        if (AudioUnitRender(u, &flags, &at, 0, 512, &out.list))
            level = -1;
        for (int i = 0; i < 512 && level >= 0; i++)
            level += fabsf(g_out[0][i]);
    }
    AudioUnitUninitialize(u);
    AudioComponentInstanceDispose(u);
    return level;
}

/* how many of the bundle's pointers hold the address of name */
static int pointers_to(const char *name)
{
    uint64_t want = (uint64_t)dlsym(RTLD_DEFAULT, name);
    int n = 0;
    for (uint32_t i = 0; want && i < _dyld_image_count(); i++) {
        if (!strstr(_dyld_get_image_name(i), "/AudioDSP.component/"))
            continue;
        const struct mach_header_64 *mh = (const void *)_dyld_get_image_header(i);
        const uint8_t *lc = (const uint8_t *)(mh + 1);
        for (uint32_t c = 0; c < mh->ncmds; c++, lc += ((const struct load_command *)lc)->cmdsize) {
            const struct segment_command_64 *sg = (const void *)lc;
            if (sg->cmd != LC_SEGMENT_64 || strncmp(sg->segname, "__DATA", 6))
                continue;
            const uint64_t *p = (const uint64_t *)(sg->vmaddr + _dyld_get_image_vmaddr_slide(i));
            for (uint64_t k = 0; k < sg->filesize / 8; k++)
                n += p[k] == want;
        }
    }
    return n;
}

int main(void)
{
    for (int i = 0; i < 512; i++)
        g_in[i] = 0.25f * sinf((float)i * 6.2831853f * 8 / 512);
    AudioComponentDescription d = { kAudioUnitType_Effect, 0, kAudioUnitManufacturer_Apple, 0, 0 };
    AudioComponent c = NULL;
    int n = 0, bad = 0;
    while ((c = AudioComponentFindNext(c, &d)) != NULL) {
        AudioComponentDescription g;
        AudioComponentGetDescription(c, &g);
        /* voice isolation refuses this format on a Mac too, and 'mrev', 'raac' and 'tmpt' take the interpreter seconds
           each.  'nsnd' is left out for what it does to the effect after it: its network thread signals that it is done
           before it is, and by then the program may have disposed of the unit and started the next, which now and then
           finds its buffers gone.  A rest of 0.1 ms after that signal brings the crash about under Rosetta too. */
        if (g.componentSubType == 'vois' || g.componentSubType == 'raac' || g.componentSubType == 'tmpt' ||
            g.componentSubType == 'mrev' || g.componentSubType == 'nsnd')
            continue;
        double level = run(c);
        n++;
        if (level < 0) {
            printf("%c%c%c%c %f\n", (char)(g.componentSubType >> 24), (char)(g.componentSubType >> 16),
                   (char)(g.componentSubType >> 8), (char)g.componentSubType, level);
            bad++;
        }
    }
    dlopen("/System/Library/Components/AudioDSP.component/Contents/MacOS/AudioDSP", RTLD_NOW);
    int bound = pointers_to("_ZN2IR15FFTFilterKernelIfE5resetEv") > 0 &&
                pointers_to("_ZN2IR17FixedIntegerDelayIfE5resetEv") > 0 && pointers_to("_ZN2IR9FFTFilterIfEC1Ev") > 0;
    if (n >= 10 && !bad && bound)
        printf("OK\n");
    else
        printf("effects %d bad %d, weak imports %s\n", n, bad, bound ? "bound" : "left null");
    return 0;
}
