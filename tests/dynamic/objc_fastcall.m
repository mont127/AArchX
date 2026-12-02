/*
 * objc_msgSend from translated code takes a short way in native mode once a
 * thread has made the same send before (ocerz_objc_fastcall, src/objcbridge.c).
 * Every send here is repeated many times so that the later ones go that way,
 * and each one is checked every time: host methods with narrow, float, double
 * and BOOL arguments and results, methods of a guest class, a nil receiver, a
 * method changed between two sends by class_addMethod, by
 * method_exchangeImplementations (which ocerz does not see) and by
 * class_replaceMethod, an object whose class KVO swaps, an exception out of a
 * host method the guest catches, and errno across sends.  Prints OK.  Built
 * with -DHOST_ONLY it defines no class of its own, for a program linked like
 * Wine's loader, whose image lies below 12 GB; the strings and arrays the
 * host methods take are made at run time in both builds, since a literal laid
 * down in such an image holds guest addresses the host cannot follow.
 */
#import <Foundation/Foundation.h>
#include <errno.h>
#include <objc/runtime.h>
#include <stdio.h>

#define ROUNDS 2000

static int g_bad;

static void check(int ok, const char *what, long round)
{
    if (!ok && g_bad++ < 10)
        printf("bad: %s (round %ld)\n", what, round);
}

#ifndef HOST_ONLY
@interface Mine : NSObject
@property(nonatomic) long value;
- (long)twice:(long)v;
- (long)thrice:(long)v;
- (double)scale:(double)d by:(float)f;
- (BOOL)isOdd:(long)v;
- (signed char)narrow:(signed char)c;
- (long)sum6:(long)a b:(long)b c:(long)c d:(long)d e:(long)e f:(long)f;
@end

@implementation Mine
- (long)twice:(long)v { return v * 2; }
- (long)thrice:(long)v { return v * 3; }
- (double)scale:(double)d by:(float)f { return d * f; }
- (BOOL)isOdd:(long)v { return (v & 1) != 0; }
- (signed char)narrow:(signed char)c { return (signed char)(c - 1); }
- (long)sum6:(long)a b:(long)b c:(long)c d:(long)d e:(long)e f:(long)f { return a + 2 * b + 3 * c + 4 * d + 5 * e + 6 * f; }
@end

@interface Watcher : NSObject
@property(nonatomic) long seen;
@end

@implementation Watcher
- (void)observeValueForKeyPath:(NSString *)path ofObject:(id)obj change:(NSDictionary *)change context:(void *)ctx
{
    self.seen++;
}
@end

#endif

#define STR(text) [NSString stringWithUTF8String:text]

static void host_sends(void)
{
    NSString *s = [NSString stringWithUTF8String:"Hello fast sends \xc5\xa1"];
    NSNumber *neg = [NSNumber numberWithInt:-123456];
    NSNumber *ch = [NSNumber numberWithChar:-5];
    NSNumber *us = [NSNumber numberWithUnsignedShort:65535];
    NSDate *d = [NSDate dateWithTimeIntervalSince1970:1234.5];
    NSString *nothing = nil;
    for (long i = 0; i < ROUNDS; i++) {
        check([s length] == 18, "length", i);
        check([s characterAtIndex:17] == 0x161, "characterAtIndex", i);
        check([s hasPrefix:STR("Hello")] == YES && [s hasPrefix:STR("hello")] == NO, "hasPrefix", i);
        check([neg intValue] == -123456 && [neg longLongValue] == -123456, "intValue", i);
        check([ch charValue] == -5 && [ch intValue] == -5, "charValue", i);
        check([us unsignedShortValue] == 65535 && [us intValue] == 65535, "unsignedShortValue", i);
        check([d timeIntervalSince1970] == 1234.5, "timeIntervalSince1970", i);
        NSNumber *f = [NSNumber numberWithFloat:(float)i + 0.25f];
        check([f floatValue] == (float)i + 0.25f && [f doubleValue] == (double)((float)i + 0.25f), "floatValue", i);
        NSNumber *c = [NSNumber numberWithChar:(char)(i - 100)];
        check([c charValue] == (char)(i - 100), "numberWithChar", i);
        check([nothing length] == 0 && [nothing characterAtIndex:3] == 0, "nil receiver", i);
    }
}

#ifndef HOST_ONLY
static NSUInteger replaced_hash(id self, SEL _cmd) { return 4242; }
static long replaced_twice(id self, SEL _cmd, long v) { return v * 20; }

static void guest_sends(void)
{
    Mine *m = [Mine new];
    for (long i = 0; i < ROUNDS; i++) {
        check([m twice:i] == 2 * i, "twice", i);
        check([m scale:1.5 by:(float)i] == 1.5 * (float)i, "scale:by:", i);
        check([m isOdd:i] == (i & 1), "isOdd", i);
        check([m narrow:(signed char)i] == (signed char)((signed char)i - 1), "narrow", i);
        check([m sum6:i b:1 c:2 d:3 e:4 f:5] == i + 2 + 6 + 12 + 20 + 30, "sum6", i);
        m.value = i;
        check(m.value == i, "property", i);
    }
}

static void changed_methods(void)
{
    Mine *m = [Mine new];
    NSUInteger before = [m hash];
    for (long i = 0; i < ROUNDS; i++)
        check([m hash] == before, "inherited hash", i);
    class_addMethod([Mine class], @selector(hash), (IMP)replaced_hash, "Q@:");
    for (long i = 0; i < ROUNDS; i++)
        check([m hash] == 4242, "hash after class_addMethod", i);

    Method two = class_getInstanceMethod([Mine class], @selector(twice:));
    Method three = class_getInstanceMethod([Mine class], @selector(thrice:));
    method_exchangeImplementations(two, three);
    for (long i = 0; i < ROUNDS; i++)
        check([m twice:i] == 3 * i && [m thrice:i] == 2 * i, "after method_exchangeImplementations", i);
    method_exchangeImplementations(two, three);
    for (long i = 0; i < ROUNDS; i++)
        check([m twice:i] == 2 * i && [m thrice:i] == 3 * i, "exchanged back", i);

    class_replaceMethod([Mine class], @selector(twice:), (IMP)replaced_twice, "q@:q");
    for (long i = 0; i < ROUNDS; i++)
        check([m twice:i] == 20 * i, "after class_replaceMethod", i);
}

static void kvo(void)
{
    Mine *m = [Mine new];
    Watcher *w = [Watcher new];
    for (long i = 0; i < ROUNDS; i++) {
        m.value = i;
        check(m.value == i, "value before KVO", i);
    }
    [m addObserver:w forKeyPath:@"value" options:0 context:NULL];
    for (long i = 0; i < ROUNDS; i++) {
        m.value = i;
        check(m.value == i && w.seen == i + 1, "value under KVO", i);
    }
    [m removeObserver:w forKeyPath:@"value"];
    for (long i = 0; i < ROUNDS; i++) {
        m.value = i;
        check(m.value == i && w.seen == ROUNDS, "value after KVO", i);
    }
}

#endif

static void exceptions(void)
{
    NSArray *a = [NSArray arrayWithObjects:[NSNumber numberWithInt:1], [NSNumber numberWithInt:2],
                                           [NSNumber numberWithInt:3], nil];
    long caught = 0;
    for (long i = 0; i < ROUNDS; i++) {
        check([[a objectAtIndex:i % 3] longValue] == i % 3 + 1, "objectAtIndex", i);
        if (i % 50 == 49) {
            @try {
                [a objectAtIndex:99];
                check(0, "no exception out of range", i);
            } @catch (NSException *e) {
                caught += [[e name] isEqualToString:NSRangeException];
            }
        }
    }
    check(caught == ROUNDS / 50, "exceptions caught", caught);
}

static void errno_kept(void)
{
    NSString *s = STR("errno");
    NSFileManager *fm = [NSFileManager defaultManager];
    for (long i = 0; i < ROUNDS; i++) {
        errno = 1234;
        check([s length] == 5 && errno == 1234, "errno kept", i);
        if (i % 100 == 0) {
            errno = 0;
            BOOL there = [fm fileExistsAtPath:STR("/nonexistent/objc_fastcall")];
            check(!there && errno == ENOENT, "errno from a send", i);
        }
    }
}

int main(void)
{
    @autoreleasepool {
        host_sends();
#ifndef HOST_ONLY
        guest_sends();
        changed_methods();
        kvo();
#endif
        exceptions();
        errno_kept();
    }
    puts(g_bad ? "BAD" : "OK");
    return g_bad != 0;
}
