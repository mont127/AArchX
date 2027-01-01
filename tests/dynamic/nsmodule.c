/*
 * dyld's first API, NSSymbol and NSModule: what is defined, what an NSSymbol
 * and an NSModule give back, images added by path, and a bundle linked from a
 * file and from memory.  nsmodule.out is Rosetta's output.  Built three ways:
 * NS_LIB is the library it links, NS_BUNDLE the bundle beside it, and neither
 * the program.  Native mode runs it too (tests/run_native_tests.sh), and is
 * where a second dlsym in a library the first had loaded found nothing.
 */
#if defined NS_LIB
int lib_data = 9;
int lib_fn(void) { return 7; }
#elif defined NS_BUNDLE
#include <stdio.h>
int mod_value = 41;
int mod_fn(void) { return ++mod_value; }
__attribute__((constructor)) static void up(void) { puts("module initialized"); }
#else
#include <dlfcn.h>
#include <fcntl.h>
#include <mach-o/dyld.h>
#include <mach-o/loader.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

int lib_fn(void);
__attribute__((visibility("default"))) int main_sym(void) { return 3; }

static const char *leaf(const char *p)
{
    const char *s = p ? strrchr(p, '/') : NULL;
    return p ? (s ? s + 1 : p) : "(null)";
}
static int defined(const char *name) { return NSIsSymbolNameDefined(name) != 0; }
static int call(NSSymbol s) { return s ? ((int (*)(void))NSAddressOfSymbol(s))() : -1; }

static void link_and_use(NSObjectFileImage image, const char *how)
{
    size_t size = 77;
    printf("%s: before, symbol %d section %d\n", how, NSIsSymbolDefinedInObjectFileImage(image, "_mod_fn"),
           NSGetSectionDataInObjectFileImage(image, "__TEXT", "__text", &size) != NULL);
    NSModule m = NSLinkModule(image, "a module", NSLINKMODULE_OPTION_RETURN_ON_ERROR);
    printf("%s: linked %d, again the same %d\n", how, m != NULL,
           NSLinkModule(image, "a module", NSLINKMODULE_OPTION_RETURN_ON_ERROR) == m);
    void *text = NSGetSectionDataInObjectFileImage(image, "__TEXT", "__text", &size);
    printf("%s: after, symbol %d other %d section %d\n", how, NSIsSymbolDefinedInObjectFileImage(image, "_mod_fn"),
           NSIsSymbolDefinedInObjectFileImage(image, "_nope"), text && size > 0 && size < 4096);
    NSSymbol s = NSLookupSymbolInModule(m, "_mod_fn");
    printf("%s: %d %d, missing %d, defined %d\n", how, call(s), call(s), NSLookupSymbolInModule(m, "_nope") != NULL,
           defined("_mod_fn"));
    printf("%s: unlinked %d destroyed %d\n", how, NSUnLinkModule(m, NSUNLINKMODULE_OPTION_NONE) != 0,
           NSDestroyObjectFileImage(image) != 0);
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    static const char *const names[] = { "_malloc", "_main_sym", "_lib_fn", "_lib_data", "_environ", "_objc_msgSend",
                                         "_OBJC_CLASS_$_NSObject", "_no_such_name", "malloc", "", "_CGLGetVersion" };
    for (unsigned i = 0; i < sizeof names / sizeof names[0]; i++)
        printf("'%s' %d %d\n", names[i], defined(names[i]), NSIsSymbolNameDefinedWithHint(names[i], "libSystem") != 0);

    NSSymbol s = NSLookupAndBindSymbol("_main_sym");
    printf("main_sym is itself %d\n", NSAddressOfSymbol(s) == (void *)main_sym);
    printf("module %s\n", leaf(NSNameOfModule(NSModuleForSymbol(s))));
    s = NSLookupAndBindSymbolWithHint("_lib_fn", "nsmodule");
    printf("lib_fn %d in %s\n", call(s), leaf(NSLibraryNameForModule(NSModuleForSymbol(s))));
    printf("missing %d, of no symbol %d\n", NSLookupAndBindSymbol("_no_such_name") != NULL, NSAddressOfSymbol(NULL) != NULL);
    void *(*get)(size_t) = (void *(*)(size_t))NSAddressOfSymbol(NSLookupAndBindSymbol("_malloc"));
    void *p = get(32);
    printf("malloc %d\n", p != NULL);
    free(p);

    const struct mach_header *h = NSAddImage("./libnsmodule.dylib", NSADDIMAGE_OPTION_RETURN_ON_ERROR);
    printf("image %d, in it %d %d\n", h && h->magic == MH_MAGIC_64, NSIsSymbolNameDefinedInImage(h, "_lib_fn") != 0,
           NSIsSymbolNameDefinedInImage(h, "_main_sym") != 0);
    s = NSLookupSymbolInImage(h, "_lib_data", NSLOOKUPSYMBOLINIMAGE_OPTION_BIND);
    printf("lib_data %d\n", s ? *(int *)NSAddressOfSymbol(s) : -1);
    printf("no image %d, not loaded %d\n", NSAddImage("./none.dylib", NSADDIMAGE_OPTION_RETURN_ON_ERROR) != NULL,
           NSAddImage("/usr/lib/libz.1.dylib", NSADDIMAGE_OPTION_RETURN_ONLY_IF_LOADED) != NULL);
    printf("libraries %d %d, inflate %d\n", NSAddLibrary("/usr/lib/libz.1.dylib") != 0,
           NSAddLibraryWithSearching("./none.dylib") != 0, defined("_inflate"));
    NSLinkEditErrors kind = 99;
    int number = 99;
    const char *file = "x", *text = "x";
    NSLinkEditError(&kind, &number, &file, &text);
    printf("error %d %d %d %d\n", kind, number, file != NULL, text != NULL);

    NSObjectFileImage image = NULL;
    printf("no file %d\n", NSCreateObjectFileImageFromFile("./none.bundle", &image));
    printf("a file %d\n", NSCreateObjectFileImageFromFile("./nsmodule.bundle", &image));
    link_and_use(image, "file");
    int fd = open("./nsmodule2.bundle", O_RDONLY);
    struct stat st;
    if (fd < 0 || fstat(fd, &st) != 0)
        return 1;
    void *bytes = valloc((size_t)st.st_size);
    if (read(fd, bytes, (size_t)st.st_size) != st.st_size)
        return 1;
    close(fd);
    printf("memory %d\n", NSCreateObjectFileImageFromMemory(bytes, (size_t)st.st_size, &image));
    link_and_use(image, "memory");
    memset(bytes, 0, 64);
    printf("junk %d\n", NSCreateObjectFileImageFromMemory(bytes, 64, &image));

    printf("versions %x %x %d %d\n", NSVersionOfRunTimeLibrary("nsmodule"), NSVersionOfLinkTimeLibrary("nsmodule"),
           NSVersionOfRunTimeLibrary("zork"), NSVersionOfLinkTimeLibrary("zork"));
    printf("System %d %d\n", NSVersionOfRunTimeLibrary("System") > 0, NSVersionOfLinkTimeLibrary("System") > 0);

    /* how programs found an OpenGL function before CGLGetProcAddress-like calls: Apple's NSGLGetProcAddress */
    NSAddImage("/System/Library/Frameworks/OpenGL.framework/OpenGL", NSADDIMAGE_OPTION_RETURN_ON_ERROR);
    void (*version)(int *, int *) = NULL;
    if (NSIsSymbolNameDefined("_CGLGetVersion"))
        version = (void (*)(int *, int *))NSAddressOfSymbol(NSLookupAndBindSymbol("_CGLGetVersion"));
    int major = 0, minor = 0;
    if (version)
        version(&major, &minor);
    printf("CGL %d, glBegin %d\n", major, defined("_glBegin"));

    static const char *const several[] = { "objc_msgSend", "objc_retain", "class_getName", "sel_registerName" };
    for (int i = 0; i < 4; i++)
        printf("dlsym %s %d\n", several[i], dlsym(RTLD_DEFAULT, several[i]) != NULL);
    return lib_fn() == 7 ? 0 : 1;
}
#endif
