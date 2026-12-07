/*
 * What a tagged pointer's stand-in must agree with, measured on this Mac with no ocerz in the process.
 *
 * Native Foundation hands out arm64 tagged pointers: values whose bits are the object, with bit 63 set and no memory
 * behind them.  An x86_64 guest cannot hold one, so native mode will give the guest a real heap object in its place.
 * This program is the measurement that design rests on, kept apart from any bridge code so that it can be run and
 * read before there is a bridge: it is plain arm64 Objective-C, built without ARC, and uses public API only.
 *
 * It has four parts.
 *
 * "box" runs every operation once with the tagged value and once with its box, and the two answers must be the same
 * text.  The box is OcerzTaggedBox, an NSProxy subclass made with class_createInstance that keeps the tagged value
 * and asks it: forwardingTargetForSelector: and methodSignatureForSelector: hand every other message on, and only
 * the introspection surface is implemented (hash, isEqual:, description, debugDescription, class, superclass,
 * isKindOfClass:, isMemberOfClass:, respondsToSelector:, conformsToProtocol:, isProxy).  It does not implement
 * retain, release, autorelease or retainCount.  The values are an NSTaggedPointerString, an
 * NSIndirectTaggedPointerString, tagged __NSCFNumber of every integer width and of integral doubles and floats,
 * __NSTaggedDate, tagged NSIndexPath and a tagged NSMethodSignature; the operations are Foundation methods with the
 * value as receiver and as argument, the CoreFoundation functions, JSON, property lists, secure archiving,
 * collection membership, dictionary keys and isEqual: in both directions.  A value that is not tagged, or not of
 * the class named, fails: the test is then no longer about what it says.
 *
 * "indexset" does the same for NSIndexSet, whose stand-in is not a box: native code reads an index set's storage
 * without sending it a message, so the stand-in is [[NSMutableIndexSet alloc] initWithIndexSet:tagged], a heap
 * object that is a real index set.  Twenty-one operations take the tagged set and then the heap set as argument.
 *
 * "enum" calls countByEnumeratingWithState:objects:count: on each kind of collection and reports whether itemsPtr
 * is the caller's buffer or the collection's own storage, and how many of the items are tagged.  Arrays and ordered
 * sets hand out their own storage, so a bridge cannot replace a tagged item in place there and has to copy.
 *
 * "weak" pins what a weak-value table of boxes relies on: with NSProxy's own counting a live box is found again
 * through objc_loadWeakRetained with its count raised, and after the last release the slot reads nil; a box that
 * overrides retain and release to count for itself is handed a reference its count never saw.
 *
 * "forward" pins how the box reaches its value.  forwardingTargetForSelector: works for every class above but one:
 * returned an NSIndirectTaggedPointerString, the runtime raises "unrecognized selector" for a message the string
 * answers when asked directly.  So the box of that class returns nil there and its messages go the long way,
 * through methodSignatureForSelector: and forwardInvocation:, which does reach it.
 *
 * Every operation runs in a child of its own (fork), so a crash, a hang or an exception is that operation's answer
 * ("<signal 11>", "<signal 14>" after twenty seconds, "<exception NSInvalidArgumentException>") and the run goes
 * on.  The parent only forks, reads and compares; it never sends an Objective-C message, so Foundation works in
 * every child.  No answer contains an address: tagged pointers are scrambled differently in every process.  A
 * child's stderr is discarded unless -v is given, so a crash's own message does not mix into the report.
 *
 * known[] lists the operations where the box and the tagged value are measured to differ.  Each entry holds both
 * answers, and the test fails when either changes, so a difference can neither appear nor disappear unnoticed.
 * They are the calls a bridge must hand the tagged value itself and not the box: CFNumberGetType and the
 * description CoreFoundation prints answer for the box's forwarded type and not the number's own; native code
 * comparing two method signatures reads the argument's storage without sending it a message and faults on a box;
 * and for the string that is forwarded by invocation, a variadic method loses its arguments, stringWithString:
 * copies where the tagged value would be returned as it is.  They were measured on macOS 26.6 and 27.0; a Mac that
 * answers differently fails here and prints both answers.
 *
 * Two entries are marked as moving.  A framework that reads the storage of the string forwarded by invocation
 * stops the process (signal 5), and which call does so is not fixed: +[NSURL URLWithString:] on macOS 26.6 and
 * not on 27.0, +[NSCharacterSet characterSetWithCharactersInString:] on 27.0 and not on 26.6.  For those the box
 * may answer either as pinned or as the tagged value does, and nothing else.  So the calls where that box is
 * unsafe are not a list a bridge can rely on.
 *
 * Usage: tagged_equivalence [-v] [box|indexset|enum|weak|forward ...].  Exit 0 when every operation is as expected.
 */
#import <CoreFoundation/CoreFoundation.h>
#import <Foundation/Foundation.h>
#import <objc/runtime.h>
#include <fcntl.h>
#include <signal.h>
#include <stdio.h>
#include <string.h>
#include <sys/wait.h>
#include <unistd.h>

extern id objc_storeWeak(id *location, id object);
extern id objc_loadWeakRetained(id *location);
extern id objc_loadWeak(id *location);
extern void objc_destroyWeak(id *location);
extern id objc_retain(id object);
extern void objc_release(id object);

#define S(...) [NSString stringWithFormat:__VA_ARGS__]
#define B(...) ((__VA_ARGS__) ? @"YES" : @"NO")
#define SEP '\x1f'

typedef NSString *(^op_block)(id v, id t);

@interface OcerzTaggedBox : NSProxy {
@public
    id tagged;
    BOOL by_invocation;
}
@end

static int box_deallocs;

@implementation OcerzTaggedBox
+ (id)boxFor:(id)value
{
    OcerzTaggedBox *b = class_createInstance(self, 0);
    b->tagged = value;
    b->by_invocation = !strcmp(object_getClassName(value), "NSIndirectTaggedPointerString");
    return b;
}
- (id)forwardingTargetForSelector:(SEL)sel { return by_invocation ? nil : tagged; }
- (NSMethodSignature *)methodSignatureForSelector:(SEL)sel { return [tagged methodSignatureForSelector:sel]; }
- (void)forwardInvocation:(NSInvocation *)invocation { [invocation invokeWithTarget:tagged]; }
- (NSUInteger)hash { return [tagged hash]; }
- (BOOL)isEqual:(id)other { return [tagged isEqual:other]; }
- (NSString *)description { return [tagged description]; }
- (NSString *)debugDescription { return [tagged debugDescription]; }
- (Class)class { return [tagged class]; }
- (Class)superclass { return [tagged superclass]; }
- (BOOL)isKindOfClass:(Class)cls { return [tagged isKindOfClass:cls]; }
- (BOOL)isMemberOfClass:(Class)cls { return [tagged isMemberOfClass:cls]; }
- (BOOL)respondsToSelector:(SEL)sel { return [tagged respondsToSelector:sel]; }
- (BOOL)conformsToProtocol:(Protocol *)protocol { return [tagged conformsToProtocol:protocol]; }
- (BOOL)isProxy { return [tagged isProxy]; }
- (void)dealloc
{
    box_deallocs++;
    [super dealloc];
}
@end

@interface OcerzCountingBox : OcerzTaggedBox {
@public
    long own;
}
@end

@implementation OcerzCountingBox
- (id)retain
{
    own++;
    return self;
}
- (oneway void)release
{
    if (--own == 0)
        [self dealloc];
}
- (NSUInteger)retainCount { return (NSUInteger)own; }
@end

static int is_tagged(id v) { return (int)((uintptr_t)v >> 63); }

static NSString *val(id o);

static NSString *val_list(id collection, BOOL sorted)
{
    NSMutableArray *parts = [NSMutableArray array];
    for (id e in collection)
        [parts addObject:val(e)];
    if (sorted)
        [parts sortUsingSelector:@selector(compare:)];
    return [parts componentsJoinedByString:@","];
}

static NSString *val(id o)
{
    if (!o)
        return @"nil";
    if ([o isKindOfClass:[NSString class]])
        return S(@"\"%@\"", o);
    if ([o isKindOfClass:[NSNumber class]])
        return S(@"%s:%@", [o objCType], [o stringValue]);
    if ([o isKindOfClass:[NSDate class]])
        return S(@"date:%.6f", [o timeIntervalSinceReferenceDate]);
    if ([o isKindOfClass:[NSData class]])
        return S(@"data:%@", [o base64EncodedStringWithOptions:0]);
    if ([o isKindOfClass:[NSArray class]] || [o isKindOfClass:[NSOrderedSet class]])
        return S(@"[%@]", val_list(o, NO));
    if ([o isKindOfClass:[NSSet class]])
        return S(@"set(%@)", val_list(o, YES));
    if ([o isKindOfClass:[NSDictionary class]]) {
        NSMutableArray *parts = [NSMutableArray array];
        for (id k in o)
            [parts addObject:S(@"%@=%@", val(k), val([o objectForKey:k]))];
        [parts sortUsingSelector:@selector(compare:)];
        return S(@"{%@}", [parts componentsJoinedByString:@","]);
    }
    if ([o isKindOfClass:[NSIndexSet class]]) {
        NSMutableArray *parts = [NSMutableArray array];
        [o enumerateRangesUsingBlock:^(NSRange r, BOOL *stop) {
            [parts addObject:S(@"%lu+%lu", (unsigned long)r.location, (unsigned long)r.length)];
        }];
        return S(@"indexes(%@)", [parts componentsJoinedByString:@","]);
    }
    if ([o isKindOfClass:[NSIndexPath class]]) {
        NSMutableArray *parts = [NSMutableArray array];
        for (NSUInteger i = 0; i < [o length]; i++)
            [parts addObject:S(@"%lu", (unsigned long)[o indexAtPosition:i])];
        return S(@"path(%@)", [parts componentsJoinedByString:@"."]);
    }
    if ([o isKindOfClass:[NSError class]])
        return S(@"error(%@ %ld)", [o domain], (long)[o code]);
    if ([o isKindOfClass:[NSURL class]])
        return S(@"url(%@)", [o absoluteString]);
    return S(@"<%s>", object_getClassName(o));
}

static NSString *cls(id o) { return o ? S(@"%s", object_getClassName(o)) : @"nil"; }

static NSString *hex(const void *p, size_t n)
{
    NSMutableString *s = [NSMutableString string];
    for (size_t i = 0; i < n; i++)
        [s appendFormat:@"%02x", ((const unsigned char *)p)[i]];
    return s;
}

static NSString *range(NSRange r) { return S(@"%ld+%lu", r.location == NSNotFound ? -1L : (long)r.location, (unsigned long)r.length); }

static NSString *cfrange(CFRange r) { return S(@"%ld+%ld", (long)r.location, (long)r.length); }

static NSMutableArray *op_names;
static NSMutableArray *op_blocks;

static void add(NSString *name, op_block block)
{
    [op_names addObject:name];
    [op_blocks addObject:[[block copy] autorelease]];
}

#define OP(name, ...) add(name, ^NSString *(id v, id t) { return __VA_ARGS__; })

struct subject {
    const char *name;
    const char *class_name;
    char kind;
    id (*make)(void);
};

static id make_short_string(void) { return [NSString stringWithUTF8String:"ab"]; }
static id make_digit_string(void) { return [NSString stringWithFormat:@"%d", 1234]; }
static id make_indirect_string(void) { return NSStringFromSelector(@selector(countByEnumeratingWithState:objects:count:)); }
static id make_int(void) { return [NSNumber numberWithInt:42]; }
static id make_negative_int(void) { return [NSNumber numberWithInt:-1]; }
static id make_char(void) { return [NSNumber numberWithChar:7]; }
static id make_short(void) { return [NSNumber numberWithShort:-300]; }
static id make_long_long(void) { return [NSNumber numberWithLongLong:1LL << 40]; }
static id make_unsigned_long(void) { return [NSNumber numberWithUnsignedLong:5]; }
static id make_double_two(void) { return [NSNumber numberWithDouble:2.0]; }
static id make_double_negative(void) { return [NSNumber numberWithDouble:-3.0]; }
static id make_double_large(void) { return [NSNumber numberWithDouble:1e15]; }
static id make_float_three(void) { return [NSNumber numberWithFloat:3.0f]; }
static id make_date_zero(void) { return [NSDate dateWithTimeIntervalSinceReferenceDate:0]; }
static id make_date_whole(void) { return [NSDate dateWithTimeIntervalSinceReferenceDate:100000000]; }
static id make_date_fraction(void) { return [NSDate dateWithTimeIntervalSinceReferenceDate:123456.75]; }
static id make_path_one(void) { return [NSIndexPath indexPathWithIndex:3]; }
static id make_path_two(void)
{
    NSUInteger indexes[] = {1, 2};
    return [NSIndexPath indexPathWithIndexes:indexes length:2];
}
static id make_signature(void) { return [NSMethodSignature signatureWithObjCTypes:"v@:"]; }

static const struct subject box_subjects[] = {
    {"string \"ab\"", "NSTaggedPointerString", 's', make_short_string},
    {"string \"1234\"", "NSTaggedPointerString", 's', make_digit_string},
    {"string from a selector", "NSIndirectTaggedPointerString", 's', make_indirect_string},
    {"number int 42", "__NSCFNumber", 'n', make_int},
    {"number int -1", "__NSCFNumber", 'n', make_negative_int},
    {"number char 7", "__NSCFNumber", 'n', make_char},
    {"number short -300", "__NSCFNumber", 'n', make_short},
    {"number long long 2^40", "__NSCFNumber", 'n', make_long_long},
    {"number unsigned long 5", "__NSCFNumber", 'n', make_unsigned_long},
    {"number double 2.0", "__NSCFNumber", 'n', make_double_two},
    {"number double -3.0", "__NSCFNumber", 'n', make_double_negative},
    {"number double 1e15", "__NSCFNumber", 'n', make_double_large},
    {"number float 3.0", "__NSCFNumber", 'n', make_float_three},
    {"date 0", "__NSTaggedDate", 'd', make_date_zero},
    {"date 100000000", "__NSTaggedDate", 'd', make_date_whole},
    {"date 123456.75", "__NSTaggedDate", 'd', make_date_fraction},
    {"index path 3", "NSIndexPath", 'p', make_path_one},
    {"index path 1.2", "NSIndexPath", 'p', make_path_two},
    {"method signature v@:", "NSMethodSignature", 'm', make_signature},
};

static Class cluster_of(char kind)
{
    switch (kind) {
    case 's': return [NSString class];
    case 'n': return [NSNumber class];
    case 'd': return [NSDate class];
    case 'p': return [NSIndexPath class];
    default: return [NSMethodSignature class];
    }
}

static NSString *archive(id root)
{
    NSError *e = nil;
    NSData *d = [NSKeyedArchiver archivedDataWithRootObject:root requiringSecureCoding:YES error:&e];
    return d ? val(d) : val(e);
}

static NSString *archive_back(id root, Class c)
{
    NSError *e = nil;
    NSData *d = [NSKeyedArchiver archivedDataWithRootObject:root requiringSecureCoding:YES error:&e];
    if (!d)
        return val(e);
    NSSet *classes = [NSSet setWithObjects:c, [NSArray class], [NSDictionary class], [NSString class], nil];
    id back = [NSKeyedUnarchiver unarchivedObjectOfClasses:classes fromData:d error:&e];
    return back ? S(@"%@ %@", cls(back), val(back)) : val(e);
}

static NSString *json(id root)
{
    if (![NSJSONSerialization isValidJSONObject:root])
        return @"invalid";
    NSError *e = nil;
    NSData *d = [NSJSONSerialization dataWithJSONObject:root options:NSJSONWritingSortedKeys error:&e];
    return d ? [[[NSString alloc] initWithData:d encoding:NSUTF8StringEncoding] autorelease] : val(e);
}

static NSString *plist(id root, NSPropertyListFormat format)
{
    NSError *e = nil;
    BOOL valid = [NSPropertyListSerialization propertyList:root isValidForFormat:format];
    NSData *d = [NSPropertyListSerialization dataWithPropertyList:root format:format options:0 error:&e];
    if (!d)
        return S(@"valid=%@ %@", B(valid), val(e));
    id back = [NSPropertyListSerialization propertyListWithData:d options:0 format:NULL error:&e];
    return S(@"valid=%@ %@ back=%@", B(valid), val(d), val(back));
}

static void add_common_ops(char kind)
{
    Class cluster = cluster_of(kind);
    OP(@"class", NSStringFromClass([v class]));
    OP(@"superclass", NSStringFromClass([v superclass]));
    OP(@"isKindOfClass: cluster", B([v isKindOfClass:cluster]));
    OP(@"isKindOfClass: NSObject", B([v isKindOfClass:[NSObject class]]));
    OP(@"isKindOfClass: NSArray", B([v isKindOfClass:[NSArray class]]));
    OP(@"isMemberOfClass: own class", B([v isMemberOfClass:[t class]]));
    OP(@"isMemberOfClass: cluster", B([v isMemberOfClass:cluster]));
    OP(@"respondsToSelector: copyWithZone:", B([v respondsToSelector:@selector(copyWithZone:)]));
    OP(@"respondsToSelector: length", B([v respondsToSelector:@selector(length)]));
    OP(@"respondsToSelector: unknown", B([v respondsToSelector:@selector(ocerzNoSuchSelector)]));
    OP(@"conformsToProtocol: NSCopying", B([v conformsToProtocol:@protocol(NSCopying)]));
    OP(@"conformsToProtocol: NSSecureCoding", B([v conformsToProtocol:@protocol(NSSecureCoding)]));
    OP(@"conformsToProtocol: NSFastEnumeration", B([v conformsToProtocol:@protocol(NSFastEnumeration)]));
    OP(@"isProxy", B([v isProxy]));
    OP(@"hash", S(@"%lu", (unsigned long)[v hash]));
    OP(@"hash equals the tagged hash", B([v hash] == [t hash]));
    OP(@"isEqual: itself", B([v isEqual:v]));
    OP(@"isEqual: tagged", B([v isEqual:t]));
    OP(@"tagged isEqual:", B([t isEqual:v]));
    OP(@"isEqual: another object", B([v isEqual:[NSNull null]]));
    OP(@"NSNull isEqual:", B([[NSNull null] isEqual:v]));
    OP(@"isEqual: nil", B([v isEqual:nil]));
    OP(@"performSelector: hash", S(@"%lu", (unsigned long)[v performSelector:@selector(hash)]));
    OP(@"CFEqual with tagged", B(CFEqual((CFTypeRef)v, (CFTypeRef)t)));
    OP(@"CFEqual from tagged", B(CFEqual((CFTypeRef)t, (CFTypeRef)v)));
    OP(@"CFHash", S(@"%lu", (unsigned long)CFHash((CFTypeRef)v)));
    OP(@"CFGetTypeID equals the tagged one", B(CFGetTypeID((CFTypeRef)v) == CFGetTypeID((CFTypeRef)t)));
    OP(@"CFCopyDescription is the tagged one", ({
        CFStringRef a = CFCopyDescription((CFTypeRef)v), b = CFCopyDescription((CFTypeRef)t);
        B(CFEqual(a, b));
    }));
    OP(@"NSArray containsObject:", B([[NSArray arrayWithObject:t] containsObject:v]));
    OP(@"NSArray of it containsObject: tagged", B([[NSArray arrayWithObject:v] containsObject:t]));
    OP(@"NSArray indexOfObject:", S(@"%ld", (long)[[NSArray arrayWithObjects:[NSNull null], t, nil] indexOfObject:v]));
    OP(@"NSArray isEqualToArray:", B([[NSArray arrayWithObject:v] isEqualToArray:[NSArray arrayWithObject:t]]));
    OP(@"NSMutableArray removeObject:", ({
        NSMutableArray *a = [NSMutableArray arrayWithObjects:[NSNull null], t, nil];
        [a removeObject:v];
        S(@"%lu", (unsigned long)[a count]);
    }));
    OP(@"NSSet member:", B([[NSSet setWithObject:t] member:v] != nil));
    OP(@"NSSet of it member: tagged", B([[NSSet setWithObject:v] member:t] != nil));
    OP(@"NSMutableSet add both", ({
        NSMutableSet *s = [NSMutableSet set];
        [s addObject:t];
        [s addObject:v];
        S(@"%lu", (unsigned long)[s count]);
    }));
    OP(@"NSCountedSet countForObject:", ({
        NSCountedSet *s = [[[NSCountedSet alloc] init] autorelease];
        [s addObject:t];
        [s addObject:v];
        S(@"%lu", (unsigned long)[s countForObject:t]);
    }));
    OP(@"NSDictionary keyed by tagged, looked up", val([[NSDictionary dictionaryWithObject:@"x" forKey:t] objectForKey:v]));
    OP(@"NSDictionary keyed by it, looked up by tagged", val([[NSDictionary dictionaryWithObject:@"x" forKey:v] objectForKey:t]));
    OP(@"NSMutableDictionary set twice", ({
        NSMutableDictionary *d = [NSMutableDictionary dictionary];
        [d setObject:@"x" forKey:t];
        [d setObject:@"y" forKey:v];
        S(@"%lu %@", (unsigned long)[d count], val([d objectForKey:t]));
    }));
    OP(@"NSDictionary allKeysForObject:", S(@"%lu", (unsigned long)[[[NSDictionary dictionaryWithObject:t forKey:@"k"] allKeysForObject:v] count]));
    OP(@"CFDictionary keyed by tagged, looked up", ({
        CFMutableDictionaryRef d = CFDictionaryCreateMutable(NULL, 0, &kCFTypeDictionaryKeyCallBacks, &kCFTypeDictionaryValueCallBacks);
        CFDictionarySetValue(d, (const void *)t, CFSTR("x"));
        val((id)CFDictionaryGetValue(d, (const void *)v));
    }));
    OP(@"CFDictionary keyed by it, looked up by tagged", ({
        CFMutableDictionaryRef d = CFDictionaryCreateMutable(NULL, 0, &kCFTypeDictionaryKeyCallBacks, &kCFTypeDictionaryValueCallBacks);
        CFDictionarySetValue(d, (const void *)v, CFSTR("x"));
        val((id)CFDictionaryGetValue(d, (const void *)t));
    }));
    OP(@"CFSet contains", ({
        CFMutableSetRef s = CFSetCreateMutable(NULL, 0, &kCFTypeSetCallBacks);
        CFSetAddValue(s, (const void *)t);
        B(CFSetContainsValue(s, (const void *)v));
    }));
    OP(@"CFArray index of value", ({
        const void *values[] = {(const void *)t};
        CFArrayRef a = CFArrayCreate(NULL, values, 1, &kCFTypeArrayCallBacks);
        S(@"%ld", (long)CFArrayGetFirstIndexOfValue(a, CFRangeMake(0, 1), (const void *)v));
    }));
    OP(@"NSMapTable strong keys", ({
        NSMapTable *m = [NSMapTable strongToStrongObjectsMapTable];
        [m setObject:@"x" forKey:t];
        val([m objectForKey:v]);
    }));
    OP(@"NSHashTable containsObject:", ({
        NSHashTable *h = [NSHashTable hashTableWithOptions:NSPointerFunctionsStrongMemory];
        [h addObject:t];
        B([h containsObject:v]);
    }));
    OP(@"NSCache keyed by tagged", ({
        NSCache *c = [[[NSCache alloc] init] autorelease];
        [c setObject:@"x" forKey:t];
        val([c objectForKey:v]);
    }));
    OP(@"NSUserDefaults-free KVC valueForKey: self", val([v valueForKey:@"self"]));
    OP(@"NSPredicate SELF == tagged", B([[NSPredicate predicateWithFormat:@"SELF == %@", t] evaluateWithObject:v]));
    OP(@"NSPredicate tagged == it", B([[NSPredicate predicateWithFormat:@"SELF == %@", v] evaluateWithObject:t]));
    OP(@"copy", ({
        id c = [[v copy] autorelease];
        S(@"%@ %@ tagged=%d", cls(c), val(c), is_tagged(c));
    }));
    OP(@"secure archive", archive(v));
    OP(@"secure archive and back", archive_back(v, cluster));
    OP(@"secure archive in an array and back", archive_back([NSArray arrayWithObject:v], cluster));
    OP(@"secure archive as a dictionary value and back", archive_back([NSDictionary dictionaryWithObject:v forKey:@"k"], cluster));
    OP(@"JSON in an array", json([NSArray arrayWithObject:v]));
    OP(@"JSON as a dictionary value", json([NSDictionary dictionaryWithObject:v forKey:@"k"]));
    OP(@"JSON as a dictionary key", json([NSDictionary dictionaryWithObject:@"x" forKey:v]));
    OP(@"JSON as a fragment", ({
        NSError *e = nil;
        NSData *d = nil;
        @try {
            d = [NSJSONSerialization dataWithJSONObject:v options:NSJSONWritingFragmentsAllowed error:&e];
        } @catch (NSException *x) {
            e = nil;
        }
        d ? [[[NSString alloc] initWithData:d encoding:NSUTF8StringEncoding] autorelease] : @"refused";
    }));
    OP(@"XML property list", plist([NSArray arrayWithObject:v], NSPropertyListXMLFormat_v1_0));
    OP(@"binary property list", plist([NSArray arrayWithObject:v], NSPropertyListBinaryFormat_v1_0));
    OP(@"XML property list as a dictionary value", plist([NSDictionary dictionaryWithObject:v forKey:@"k"], NSPropertyListXMLFormat_v1_0));
    OP(@"binary property list as a dictionary key", plist([NSDictionary dictionaryWithObject:@"x" forKey:v], NSPropertyListBinaryFormat_v1_0));
    OP(@"CFPropertyListCreateData", ({
        const void *values[] = {(const void *)v};
        CFArrayRef a = CFArrayCreate(NULL, values, 1, &kCFTypeArrayCallBacks);
        CFDataRef d = CFPropertyListCreateData(NULL, a, kCFPropertyListBinaryFormat_v1_0, 0, NULL);
        d ? val((id)d) : @"refused";
    }));
    OP(@"CFPropertyListCreateDeepCopy", ({
        CFPropertyListRef c = NULL;
        if ([NSPropertyListSerialization propertyList:t isValidForFormat:NSPropertyListBinaryFormat_v1_0])
            c = CFPropertyListCreateDeepCopy(NULL, (CFPropertyListRef)v, kCFPropertyListImmutable);
        c ? S(@"%@ %@", cls((id)c), val((id)c)) : @"not a property list";
    }));
    if (kind != 'p' && kind != 'm') {
        OP(@"description", [v description]);
        OP(@"debugDescription", [v debugDescription]);
        OP(@"stringWithFormat: %@", S(@"<%@>", v));
        OP(@"CFStringCreateWithFormat %@", ({
            CFStringRef s = CFStringCreateWithFormat(NULL, NULL, CFSTR("<%@>"), v);
            val((id)s);
        }));
        OP(@"NSArray description", [[NSArray arrayWithObject:v] description]);
        OP(@"NSArray sortedArrayUsingSelector: compare:", val([[NSArray arrayWithObjects:v, t, v, nil] sortedArrayUsingSelector:@selector(compare:)]));
        OP(@"NSSortDescriptor", ({
            NSSortDescriptor *sd = [NSSortDescriptor sortDescriptorWithKey:@"self" ascending:NO];
            val([[NSArray arrayWithObjects:v, t, nil] sortedArrayUsingDescriptors:[NSArray arrayWithObject:sd]]);
        }));
    }
}

static void add_string_ops(void)
{
    OP(@"length", S(@"%lu", (unsigned long)[v length]));
    OP(@"characterAtIndex: 0", S(@"%u", [v characterAtIndex:0]));
    OP(@"characterAtIndex: past the end", S(@"%u", [v characterAtIndex:[t length]]));
    OP(@"getCharacters:range:", ({
        unichar buf[64] = {0};
        [v getCharacters:buf range:NSMakeRange(0, [t length])];
        hex(buf, [t length] * sizeof(unichar));
    }));
    OP(@"UTF8String", S(@"%s", [v UTF8String]));
    OP(@"cStringUsingEncoding: ASCII", S(@"%s", [v cStringUsingEncoding:NSASCIIStringEncoding]));
    OP(@"getCString:maxLength:encoding:", ({
        char buf[128] = {0};
        BOOL ok = [v getCString:buf maxLength:sizeof buf encoding:NSUTF8StringEncoding];
        S(@"%@ %s", B(ok), buf);
    }));
    OP(@"lengthOfBytesUsingEncoding: UTF-16", S(@"%lu", (unsigned long)[v lengthOfBytesUsingEncoding:NSUTF16StringEncoding]));
    OP(@"canBeConvertedToEncoding: ASCII", B([v canBeConvertedToEncoding:NSASCIIStringEncoding]));
    OP(@"fastestEncoding", S(@"%lu", (unsigned long)[v fastestEncoding]));
    OP(@"smallestEncoding", S(@"%lu", (unsigned long)[v smallestEncoding]));
    OP(@"dataUsingEncoding: UTF-8", val([v dataUsingEncoding:NSUTF8StringEncoding]));
    OP(@"dataUsingEncoding: UTF-16LE", val([v dataUsingEncoding:NSUTF16LittleEndianStringEncoding]));
    OP(@"uppercaseString", val([v uppercaseString]));
    OP(@"capitalizedString", val([v capitalizedString]));
    OP(@"stringByAppendingString:", val([v stringByAppendingString:@"x"]));
    OP(@"appended to a constant", val([@"x" stringByAppendingString:v]));
    OP(@"stringByAppendingFormat: keeps its argument", B([[v stringByAppendingFormat:@"-%d", 7] hasSuffix:@"-7"]));
    OP(@"stringByAppendingPathComponent:", val([v stringByAppendingPathComponent:@"f.txt"]));
    OP(@"as a path component", val([@"/tmp" stringByAppendingPathComponent:v]));
    OP(@"pathExtension", val([v pathExtension]));
    OP(@"substringToIndex: 1", val([v substringToIndex:1]));
    OP(@"substringFromIndex: 1", val([v substringFromIndex:1]));
    OP(@"substringWithRange:", val([v substringWithRange:NSMakeRange(1, 1)]));
    OP(@"compare:", S(@"%ld", (long)[v compare:@"b"]));
    OP(@"compared with", S(@"%ld", (long)[@"b" compare:v]));
    OP(@"compare: tagged", S(@"%ld", (long)[v compare:t]));
    OP(@"tagged compare:", S(@"%ld", (long)[t compare:v]));
    OP(@"compare:options: numeric", S(@"%ld", (long)[v compare:@"99" options:NSNumericSearch]));
    OP(@"caseInsensitiveCompare:", S(@"%ld", (long)[v caseInsensitiveCompare:@"AB"]));
    OP(@"localizedStandardCompare:", S(@"%ld", (long)[v localizedStandardCompare:@"b"]));
    OP(@"isEqualToString: tagged", B([v isEqualToString:t]));
    OP(@"tagged isEqualToString:", B([t isEqualToString:v]));
    OP(@"constant isEqualToString:", B([@"ab" isEqualToString:v]));
    OP(@"mutable copy isEqualToString:", B([[[t mutableCopy] autorelease] isEqualToString:v]));
    OP(@"hasPrefix:", B([v hasPrefix:@"a"]));
    OP(@"as a prefix", B([@"abc" hasPrefix:v]));
    OP(@"as a suffix", B([@"zab" hasSuffix:v]));
    OP(@"containsString:", B([v containsString:@"b"]));
    OP(@"rangeOfString:", range([v rangeOfString:@"b"]));
    OP(@"found in a constant", range([@"zabz1234z" rangeOfString:v]));
    OP(@"found case-insensitively and backwards", range([@"zABzabz" rangeOfString:v options:NSCaseInsensitiveSearch | NSBackwardsSearch]));
    OP(@"rangeOfCharacterFromSet:", range([v rangeOfCharacterFromSet:[NSCharacterSet decimalDigitCharacterSet]]));
    OP(@"characterSetWithCharactersInString:", B([[NSCharacterSet characterSetWithCharactersInString:v] characterIsMember:[t characterAtIndex:0]]));
    OP(@"componentsSeparatedByString:", val([v componentsSeparatedByString:@":"]));
    OP(@"as a separator", val([@"xab1234yabz" componentsSeparatedByString:v]));
    OP(@"componentsJoinedByString:", val([[NSArray arrayWithObjects:@"p", @"q", nil] componentsJoinedByString:v]));
    OP(@"stringByReplacingOccurrencesOfString: of it", val([@"xab1234y" stringByReplacingOccurrencesOfString:v withString:@"-"]));
    OP(@"stringByReplacingOccurrencesOfString: with it", val([@"x-y" stringByReplacingOccurrencesOfString:@"-" withString:v]));
    OP(@"stringByReplacingOccurrencesOfString: in it", val([v stringByReplacingOccurrencesOfString:@"b" withString:@"-"]));
    OP(@"stringByTrimmingCharactersInSet:", val([v stringByTrimmingCharactersInSet:[NSCharacterSet characterSetWithCharactersInString:@"a1c"]]));
    OP(@"stringByPaddingToLength:", val([v stringByPaddingToLength:8 withString:@"." startingAtIndex:0]));
    OP(@"as padding", val([@"x" stringByPaddingToLength:6 withString:v startingAtIndex:0]));
    OP(@"stringByAddingPercentEncodingWithAllowedCharacters:", val([v stringByAddingPercentEncodingWithAllowedCharacters:[NSCharacterSet letterCharacterSet]]));
    OP(@"intValue", S(@"%d", [v intValue]));
    OP(@"integerValue", S(@"%ld", (long)[v integerValue]));
    OP(@"longLongValue", S(@"%lld", [v longLongValue]));
    OP(@"doubleValue", S(@"%.17g", [v doubleValue]));
    OP(@"boolValue", B([v boolValue]));
    OP(@"stringWithString:", ({
        id c = [NSString stringWithString:v];
        S(@"%@ %@", cls(c), val(c));
    }));
    OP(@"mutableCopy", ({
        NSMutableString *m = [[v mutableCopy] autorelease];
        [m appendString:@"!"];
        S(@"%@ %@", cls(m), val(m));
    }));
    OP(@"NSMutableString appendString:", ({
        NSMutableString *m = [NSMutableString stringWithString:@"x"];
        [m appendString:v];
        val(m);
    }));
    OP(@"NSMutableString setString:", ({
        NSMutableString *m = [NSMutableString stringWithString:@"x"];
        [m setString:v];
        val(m);
    }));
    OP(@"NSMutableString insertString:atIndex:", ({
        NSMutableString *m = [NSMutableString stringWithString:@"xy"];
        [m insertString:v atIndex:1];
        val(m);
    }));
    OP(@"NSMutableString replaceOccurrencesOfString:", ({
        NSMutableString *m = [NSMutableString stringWithString:@"xab1234yab"];
        NSUInteger n = [m replaceOccurrencesOfString:v withString:@"" options:0 range:NSMakeRange(0, [m length])];
        S(@"%lu %@", (unsigned long)n, val(m));
    }));
    OP(@"NSScanner scanInteger:", ({
        NSInteger n = -1;
        BOOL ok = [[NSScanner scannerWithString:v] scanInteger:&n];
        S(@"%@ %ld", B(ok), (long)n);
    }));
    OP(@"NSScanner scanString:", ({
        NSString *got = nil;
        BOOL ok = [[NSScanner scannerWithString:@"ab1234"] scanString:v intoString:&got];
        S(@"%@ %@", B(ok), val(got));
    }));
    OP(@"NSRegularExpression matching it", ({
        NSRegularExpression *re = [NSRegularExpression regularExpressionWithPattern:@"[a-z]+|[0-9]+" options:0 error:NULL];
        range([re rangeOfFirstMatchInString:v options:0 range:NSMakeRange(0, [t length])]);
    }));
    OP(@"NSRegularExpression with it as the pattern", ({
        NSRegularExpression *re = [NSRegularExpression regularExpressionWithPattern:v options:0 error:NULL];
        S(@"%lu", (unsigned long)[re numberOfMatchesInString:@"xab1234ab" options:0 range:NSMakeRange(0, 9)]);
    }));
    OP(@"NSPredicate BEGINSWITH", B([[NSPredicate predicateWithFormat:@"SELF BEGINSWITH %@", v] evaluateWithObject:@"ab1234c"]));
    OP(@"NSPredicate LIKE on it", B([[NSPredicate predicateWithFormat:@"SELF LIKE 'a*'"] evaluateWithObject:v]));
    OP(@"NSURL URLWithString:", val([NSURL URLWithString:v]));
    OP(@"NSURL fileURLWithPath:", val([[NSURL fileURLWithPath:[@"/tmp" stringByAppendingPathComponent:v]] lastPathComponent]));
    OP(@"NSSelectorFromString", S(@"%s", sel_getName(NSSelectorFromString(v))));
    OP(@"NSClassFromString", B(NSClassFromString(v) == Nil));
    OP(@"NSNumberFormatter numberFromString:", ({
        NSNumberFormatter *f = [[[NSNumberFormatter alloc] init] autorelease];
        [f setLocale:[NSLocale localeWithLocaleIdentifier:@"en_US_POSIX"]];
        val([f numberFromString:v]);
    }));
    OP(@"NSAttributedString initWithString:", val([[[[NSAttributedString alloc] initWithString:v] autorelease] string]));
    OP(@"NSData from its UTF8String", val([NSData dataWithBytes:[v UTF8String] length:strlen([t UTF8String])]));
    OP(@"enumerateSubstringsInRange:", ({
        NSMutableArray *parts = [NSMutableArray array];
        [v enumerateSubstringsInRange:NSMakeRange(0, [t length]) options:NSStringEnumerationByComposedCharacterSequences
                           usingBlock:^(NSString *sub, NSRange r, NSRange er, BOOL *stop) { [parts addObject:sub]; }];
        S(@"%lu", (unsigned long)[parts count]);
    }));
    OP(@"CFStringGetTypeID", B(CFGetTypeID((CFTypeRef)v) == CFStringGetTypeID()));
    OP(@"CFStringGetLength", S(@"%ld", (long)CFStringGetLength((CFStringRef)v)));
    OP(@"CFStringGetCharacterAtIndex", S(@"%u", CFStringGetCharacterAtIndex((CFStringRef)v, 1)));
    OP(@"CFStringGetCharacters", ({
        UniChar buf[64] = {0};
        CFStringGetCharacters((CFStringRef)v, CFRangeMake(0, CFStringGetLength((CFStringRef)t)), buf);
        hex(buf, (size_t)CFStringGetLength((CFStringRef)t) * sizeof(UniChar));
    }));
    OP(@"CFStringGetCString", ({
        char buf[128] = {0};
        Boolean ok = CFStringGetCString((CFStringRef)v, buf, sizeof buf, kCFStringEncodingUTF8);
        S(@"%@ %s", B(ok), buf);
    }));
    OP(@"CFStringGetCStringPtr", B(CFStringGetCStringPtr((CFStringRef)v, kCFStringEncodingASCII) != NULL));
    OP(@"CFStringGetCharactersPtr", B(CFStringGetCharactersPtr((CFStringRef)v) != NULL));
    OP(@"CFStringGetBytes", ({
        UInt8 buf[128] = {0};
        CFIndex used = 0;
        CFIndex n = CFStringGetBytes((CFStringRef)v, CFRangeMake(0, CFStringGetLength((CFStringRef)t)), kCFStringEncodingUTF8, '?', false, buf, sizeof buf, &used);
        S(@"%ld %@", (long)n, hex(buf, (size_t)used));
    }));
    OP(@"CFStringGetFastestEncoding", S(@"%u", (unsigned)CFStringGetFastestEncoding((CFStringRef)v)));
    OP(@"CFStringGetSmallestEncoding", S(@"%u", (unsigned)CFStringGetSmallestEncoding((CFStringRef)v)));
    OP(@"CFStringCompare", S(@"%ld", (long)CFStringCompare((CFStringRef)v, CFSTR("b"), 0)));
    OP(@"CFStringCompare as the second string", S(@"%ld", (long)CFStringCompare(CFSTR("b"), (CFStringRef)v, 0)));
    OP(@"CFStringCompare with tagged", S(@"%ld", (long)CFStringCompare((CFStringRef)v, (CFStringRef)t, kCFCompareCaseInsensitive)));
    OP(@"CFStringHasPrefix", B(CFStringHasPrefix((CFStringRef)v, CFSTR("a"))));
    OP(@"CFStringHasPrefix as the prefix", B(CFStringHasPrefix(CFSTR("ab1234z"), (CFStringRef)v)));
    OP(@"CFStringFind", cfrange(CFStringFind((CFStringRef)v, CFSTR("b"), 0)));
    OP(@"CFStringFind as the string to find", cfrange(CFStringFind(CFSTR("zab1234z"), (CFStringRef)v, 0)));
    OP(@"CFStringGetIntValue", S(@"%d", (int)CFStringGetIntValue((CFStringRef)v)));
    OP(@"CFStringGetDoubleValue", S(@"%.17g", CFStringGetDoubleValue((CFStringRef)v)));
    OP(@"CFStringCreateCopy", ({
        CFStringRef c = CFStringCreateCopy(NULL, (CFStringRef)v);
        S(@"%@ %@ tagged=%d", cls((id)c), val((id)c), is_tagged((id)c));
    }));
    OP(@"CFStringCreateMutableCopy", ({
        CFMutableStringRef m = CFStringCreateMutableCopy(NULL, 0, (CFStringRef)v);
        CFStringAppend(m, CFSTR("!"));
        val((id)m);
    }));
    OP(@"CFStringAppend", ({
        CFMutableStringRef m = CFStringCreateMutable(NULL, 0);
        CFStringAppend(m, (CFStringRef)v);
        val((id)m);
    }));
    OP(@"CFStringCreateWithSubstring", val((id)CFStringCreateWithSubstring(NULL, (CFStringRef)v, CFRangeMake(0, 1))));
    OP(@"CFStringCreateArrayBySeparatingStrings", val((id)CFStringCreateArrayBySeparatingStrings(NULL, CFSTR("xabyab1234z"), (CFStringRef)v)));
    OP(@"CFStringCreateExternalRepresentation", val((id)CFStringCreateExternalRepresentation(NULL, (CFStringRef)v, kCFStringEncodingUTF8, 0)));
    OP(@"CFURLCreateWithString", ({
        CFURLRef u = CFURLCreateWithString(NULL, (CFStringRef)v, NULL);
        u ? val((id)CFURLGetString(u)) : @"NULL";
    }));
    OP(@"CFStringCreateWithFormat as an argument", val((id)CFStringCreateWithFormat(NULL, NULL, CFSTR("[%@|%@]"), v, t)));
    OP(@"CFStringUppercase of a copy", ({
        CFMutableStringRef m = CFStringCreateMutableCopy(NULL, 0, (CFStringRef)v);
        CFStringUppercase(m, NULL);
        val((id)m);
    }));
    OP(@"CFShow-free CFCopyTypeIDDescription", val((id)CFCopyTypeIDDescription(CFGetTypeID((CFTypeRef)v))));
}

static void add_number_ops(void)
{
    static const struct { CFNumberType type; const char *name; size_t size; } cf_types[] = {
        {kCFNumberSInt8Type, "SInt8", 1}, {kCFNumberSInt16Type, "SInt16", 2}, {kCFNumberSInt32Type, "SInt32", 4},
        {kCFNumberSInt64Type, "SInt64", 8}, {kCFNumberFloat32Type, "Float32", 4}, {kCFNumberFloat64Type, "Float64", 8},
        {kCFNumberCharType, "char", 1}, {kCFNumberShortType, "short", 2}, {kCFNumberIntType, "int", 4},
        {kCFNumberLongType, "long", 8}, {kCFNumberLongLongType, "long long", 8}, {kCFNumberFloatType, "float", 4},
        {kCFNumberDoubleType, "double", 8}, {kCFNumberCFIndexType, "CFIndex", 8}, {kCFNumberNSIntegerType, "NSInteger", 8},
        {kCFNumberCGFloatType, "CGFloat", 8},
    };
    OP(@"objCType", S(@"%s", [v objCType]));
    OP(@"charValue", S(@"%d", [v charValue]));
    OP(@"unsignedCharValue", S(@"%u", [v unsignedCharValue]));
    OP(@"shortValue", S(@"%d", [v shortValue]));
    OP(@"unsignedShortValue", S(@"%u", [v unsignedShortValue]));
    OP(@"intValue", S(@"%d", [v intValue]));
    OP(@"unsignedIntValue", S(@"%u", [v unsignedIntValue]));
    OP(@"longValue", S(@"%ld", [v longValue]));
    OP(@"unsignedLongValue", S(@"%lu", [v unsignedLongValue]));
    OP(@"longLongValue", S(@"%lld", [v longLongValue]));
    OP(@"unsignedLongLongValue", S(@"%llu", [v unsignedLongLongValue]));
    OP(@"floatValue", S(@"%.9g", [v floatValue]));
    OP(@"doubleValue", S(@"%.17g", [v doubleValue]));
    OP(@"boolValue", B([v boolValue]));
    OP(@"integerValue", S(@"%ld", (long)[v integerValue]));
    OP(@"unsignedIntegerValue", S(@"%lu", (unsigned long)[v unsignedIntegerValue]));
    OP(@"stringValue", val([v stringValue]));
    OP(@"descriptionWithLocale:", val([v descriptionWithLocale:[NSLocale localeWithLocaleIdentifier:@"de_DE"]]));
    OP(@"decimalValue", val(NSDecimalString((NSDecimal[]){[v decimalValue]}, nil)));
    OP(@"getValue:size:", ({
        unsigned char buf[16] = {0};
        NSUInteger size = 0;
        NSGetSizeAndAlignment([t objCType], &size, NULL);
        [v getValue:buf size:size];
        hex(buf, size);
    }));
    OP(@"compare: 3", S(@"%ld", (long)[v compare:[NSNumber numberWithInt:3]]));
    OP(@"compared with 3", S(@"%ld", (long)[[NSNumber numberWithInt:3] compare:v]));
    OP(@"compare: tagged", S(@"%ld", (long)[v compare:t]));
    OP(@"tagged compare:", S(@"%ld", (long)[t compare:v]));
    OP(@"compared with a heap double", S(@"%ld", (long)[[NSNumber numberWithDouble:2.5] compare:v]));
    OP(@"isEqualToNumber: tagged", B([v isEqualToNumber:t]));
    OP(@"tagged isEqualToNumber:", B([t isEqualToNumber:v]));
    OP(@"heap double isEqualToNumber:", B([[NSNumber numberWithDouble:[t doubleValue] + 0.5] isEqualToNumber:v]));
    OP(@"isEqualToValue: tagged", B([v isEqualToValue:t]));
    OP(@"tagged isEqualToValue:", B([t isEqualToValue:v]));
    OP(@"NSDecimalNumber decimalNumberWithDecimal:", val([NSDecimalNumber decimalNumberWithDecimal:[v decimalValue]]));
    OP(@"NSDecimalNumber compare:", S(@"%ld", (long)[[NSDecimalNumber decimalNumberWithString:@"3"] compare:v]));
    OP(@"NSNumberFormatter stringFromNumber:", ({
        NSNumberFormatter *f = [[[NSNumberFormatter alloc] init] autorelease];
        [f setLocale:[NSLocale localeWithLocaleIdentifier:@"en_US_POSIX"]];
        [f setNumberStyle:NSNumberFormatterDecimalStyle];
        val([f stringFromNumber:v]);
    }));
    OP(@"NSByteCountFormatter-free localizedStringFromNumber:", val([NSNumberFormatter localizedStringFromNumber:v numberStyle:NSNumberFormatterNoStyle]));
    OP(@"valueForKeyPath: @sum", val([[NSArray arrayWithObjects:v, t, nil] valueForKeyPath:@"@sum.self"]));
    OP(@"valueForKeyPath: @max", val([[NSArray arrayWithObjects:v, [NSNumber numberWithInt:-1000], nil] valueForKeyPath:@"@max.self"]));
    OP(@"NSPredicate SELF > -1000", B([[NSPredicate predicateWithFormat:@"SELF > -1000"] evaluateWithObject:v]));
    OP(@"NSPredicate BETWEEN", B([[NSPredicate predicateWithFormat:@"SELF BETWEEN %@", [NSArray arrayWithObjects:v, t, nil]] evaluateWithObject:t]));
    OP(@"NSExpression arithmetic", val([[NSExpression expressionWithFormat:@"%@ + 1", v] expressionValueWithObject:nil context:nil]));
    OP(@"stringWithFormat: of the int", S(@"%d|%@", [v intValue], v));
    OP(@"NSIndexSet indexSetWithIndex:", val([NSIndexSet indexSetWithIndex:[v unsignedCharValue]]));
    OP(@"NSDate dateWithTimeIntervalSinceReferenceDate:", val([NSDate dateWithTimeIntervalSinceReferenceDate:[v doubleValue]]));
    OP(@"CFNumberGetTypeID", B(CFGetTypeID((CFTypeRef)v) == CFNumberGetTypeID()));
    OP(@"CFNumberGetType", S(@"%ld", (long)CFNumberGetType((CFNumberRef)v)));
    OP(@"CFNumberGetByteSize", S(@"%ld", (long)CFNumberGetByteSize((CFNumberRef)v)));
    OP(@"CFNumberIsFloatType", B(CFNumberIsFloatType((CFNumberRef)v)));
    for (size_t i = 0; i < sizeof cf_types / sizeof cf_types[0]; i++) {
        CFNumberType type = cf_types[i].type;
        size_t size = cf_types[i].size;
        add(S(@"CFNumberGetValue %s", cf_types[i].name), ^NSString *(id v, id t) {
            unsigned char buf[16] = {0};
            Boolean ok = CFNumberGetValue((CFNumberRef)v, type, buf);
            return S(@"%@ %@", B(ok), hex(buf, size));
        });
    }
    OP(@"CFNumberCompare", S(@"%ld", (long)CFNumberCompare((CFNumberRef)v, (CFNumberRef)[NSNumber numberWithInt:3], NULL)));
    OP(@"CFNumberCompare as the second number", S(@"%ld", (long)CFNumberCompare((CFNumberRef)[NSNumber numberWithInt:3], (CFNumberRef)v, NULL)));
    OP(@"CFNumberCompare with tagged", S(@"%ld", (long)CFNumberCompare((CFNumberRef)v, (CFNumberRef)t, NULL)));
    OP(@"CFNumberFormatterCreateStringWithNumber", ({
        CFLocaleRef locale = CFLocaleCreate(NULL, CFSTR("en_US_POSIX"));
        CFNumberFormatterRef f = CFNumberFormatterCreate(NULL, locale, kCFNumberFormatterDecimalStyle);
        val((id)CFNumberFormatterCreateStringWithNumber(NULL, f, (CFNumberRef)v));
    }));
    OP(@"CFBooleanGetTypeID", B(CFGetTypeID((CFTypeRef)v) == CFBooleanGetTypeID()));
}

static void add_date_ops(void)
{
    OP(@"timeIntervalSinceReferenceDate", S(@"%.6f", [v timeIntervalSinceReferenceDate]));
    OP(@"timeIntervalSince1970", S(@"%.6f", [v timeIntervalSince1970]));
    OP(@"dateByAddingTimeInterval:", ({
        id d = [v dateByAddingTimeInterval:86400.5];
        S(@"%@ %@", cls(d), val(d));
    }));
    OP(@"dateByAddingTimeInterval: 0", val([v dateByAddingTimeInterval:0]));
    OP(@"timeIntervalSinceDate: tagged", S(@"%.6f", [v timeIntervalSinceDate:t]));
    OP(@"tagged timeIntervalSinceDate:", S(@"%.6f", [t timeIntervalSinceDate:v]));
    OP(@"heap date timeIntervalSinceDate:", S(@"%.6f", [[NSDate dateWithTimeIntervalSinceReferenceDate:0.123456789] timeIntervalSinceDate:v]));
    OP(@"compare: tagged", S(@"%ld", (long)[v compare:t]));
    OP(@"tagged compare:", S(@"%ld", (long)[t compare:v]));
    OP(@"compare: distantFuture", S(@"%ld", (long)[v compare:[NSDate distantFuture]]));
    OP(@"distantPast compare:", S(@"%ld", (long)[[NSDate distantPast] compare:v]));
    OP(@"earlierDate:", val([v earlierDate:[NSDate distantFuture]]));
    OP(@"laterDate: as the argument", val([[NSDate distantPast] laterDate:v]));
    OP(@"isEqualToDate: tagged", B([v isEqualToDate:t]));
    OP(@"tagged isEqualToDate:", B([t isEqualToDate:v]));
    OP(@"descriptionWithLocale:", val([v descriptionWithLocale:nil]));
    OP(@"NSDateFormatter stringFromDate:", ({
        NSDateFormatter *f = [[[NSDateFormatter alloc] init] autorelease];
        [f setLocale:[NSLocale localeWithLocaleIdentifier:@"en_US_POSIX"]];
        [f setTimeZone:[NSTimeZone timeZoneForSecondsFromGMT:0]];
        [f setDateFormat:@"yyyy-MM-dd'T'HH:mm:ss.SSS"];
        val([f stringFromDate:v]);
    }));
    OP(@"NSISO8601DateFormatter stringFromDate:", val([[[[NSISO8601DateFormatter alloc] init] autorelease] stringFromDate:v]));
    OP(@"NSCalendar components:fromDate:", ({
        NSCalendar *c = [NSCalendar calendarWithIdentifier:NSCalendarIdentifierGregorian];
        [c setTimeZone:[NSTimeZone timeZoneForSecondsFromGMT:0]];
        NSDateComponents *dc = [c components:NSCalendarUnitYear | NSCalendarUnitMonth | NSCalendarUnitDay | NSCalendarUnitHour | NSCalendarUnitMinute | NSCalendarUnitSecond fromDate:v];
        S(@"%ld-%ld-%ld %ld:%ld:%ld", (long)[dc year], (long)[dc month], (long)[dc day], (long)[dc hour], (long)[dc minute], (long)[dc second]);
    }));
    OP(@"NSCalendar dateByAddingUnit:", ({
        NSCalendar *c = [NSCalendar calendarWithIdentifier:NSCalendarIdentifierGregorian];
        [c setTimeZone:[NSTimeZone timeZoneForSecondsFromGMT:0]];
        val([c dateByAddingUnit:NSCalendarUnitMonth value:13 toDate:v options:0]);
    }));
    OP(@"NSCalendar components:fromDate:toDate:", ({
        NSCalendar *c = [NSCalendar calendarWithIdentifier:NSCalendarIdentifierGregorian];
        [c setTimeZone:[NSTimeZone timeZoneForSecondsFromGMT:0]];
        NSDateComponents *dc = [c components:NSCalendarUnitDay fromDate:[NSDate dateWithTimeIntervalSinceReferenceDate:-86400 * 10] toDate:v options:0];
        S(@"%ld", (long)[dc day]);
    }));
    OP(@"NSCalendar isDate:inSameDayAsDate:", ({
        NSCalendar *c = [NSCalendar calendarWithIdentifier:NSCalendarIdentifierGregorian];
        [c setTimeZone:[NSTimeZone timeZoneForSecondsFromGMT:0]];
        B([c isDate:v inSameDayAsDate:t]);
    }));
    OP(@"NSCalendar startOfDayForDate:", ({
        NSCalendar *c = [NSCalendar calendarWithIdentifier:NSCalendarIdentifierGregorian];
        [c setTimeZone:[NSTimeZone timeZoneForSecondsFromGMT:0]];
        val([c startOfDayForDate:v]);
    }));
    OP(@"NSDateInterval", ({
        NSDateInterval *i = [[[NSDateInterval alloc] initWithStartDate:v duration:60] autorelease];
        S(@"%@ %@ %@", val([i endDate]), B([i containsDate:t]), B([[i startDate] isEqualToDate:t]));
    }));
    OP(@"NSTimeZone secondsFromGMTForDate:", S(@"%ld", (long)[[NSTimeZone timeZoneWithName:@"Europe/Berlin"] secondsFromGMTForDate:v]));
    OP(@"NSPredicate SELF < distantFuture", B([[NSPredicate predicateWithFormat:@"SELF < %@", [NSDate distantFuture]] evaluateWithObject:v]));
    OP(@"CFDateGetTypeID", B(CFGetTypeID((CFTypeRef)v) == CFDateGetTypeID()));
    OP(@"CFDateGetAbsoluteTime", S(@"%.6f", CFDateGetAbsoluteTime((CFDateRef)v)));
    OP(@"CFDateCompare", S(@"%ld", (long)CFDateCompare((CFDateRef)v, (CFDateRef)t, NULL)));
    OP(@"CFDateCompare as the second date", S(@"%ld", (long)CFDateCompare((CFDateRef)[NSDate distantPast], (CFDateRef)v, NULL)));
    OP(@"CFDateGetTimeIntervalSinceDate", S(@"%.6f", CFDateGetTimeIntervalSinceDate((CFDateRef)v, (CFDateRef)[NSDate dateWithTimeIntervalSinceReferenceDate:-0.5])));
    OP(@"CFDateGetTimeIntervalSinceDate as the second date", S(@"%.6f", CFDateGetTimeIntervalSinceDate((CFDateRef)[NSDate dateWithTimeIntervalSinceReferenceDate:-0.5], (CFDateRef)v)));
    OP(@"CFDateFormatterCreateStringWithDate", ({
        CFLocaleRef locale = CFLocaleCreate(NULL, CFSTR("en_US_POSIX"));
        CFDateFormatterRef f = CFDateFormatterCreate(NULL, locale, kCFDateFormatterNoStyle, kCFDateFormatterNoStyle);
        CFTimeZoneRef utc = CFTimeZoneCreateWithTimeIntervalFromGMT(NULL, 0);
        CFDateFormatterSetProperty(f, kCFDateFormatterTimeZone, utc);
        CFDateFormatterSetFormat(f, CFSTR("yyyy-MM-dd HH:mm:ss.SSS"));
        val((id)CFDateFormatterCreateStringWithDate(NULL, f, (CFDateRef)v));
    }));
    OP(@"CFCalendarDecomposeAbsoluteTime of its time", ({
        CFCalendarRef c = CFCalendarCreateWithIdentifier(NULL, kCFGregorianCalendar);
        CFTimeZoneRef utc = CFTimeZoneCreateWithTimeIntervalFromGMT(NULL, 0);
        CFCalendarSetTimeZone(c, utc);
        int year = 0, month = 0;
        CFCalendarDecomposeAbsoluteTime(c, CFDateGetAbsoluteTime((CFDateRef)v), "yM", &year, &month);
        S(@"%d-%d", year, month);
    }));
}

static void add_index_path_ops(void)
{
    OP(@"length", S(@"%lu", (unsigned long)[v length]));
    OP(@"indexAtPosition: 0", S(@"%lu", (unsigned long)[v indexAtPosition:0]));
    OP(@"indexAtPosition: past the end", S(@"%ld", (long)[v indexAtPosition:5]));
    OP(@"getIndexes:range:", ({
        NSUInteger buf[4] = {0};
        [v getIndexes:buf range:NSMakeRange(0, [t length])];
        hex(buf, [t length] * sizeof(NSUInteger));
    }));
    OP(@"indexPathByAddingIndex:", ({
        id p = [v indexPathByAddingIndex:9];
        S(@"%@ %@", cls(p), val(p));
    }));
    OP(@"indexPathByRemovingLastIndex", val([v indexPathByRemovingLastIndex]));
    OP(@"compare: tagged", S(@"%ld", (long)[v compare:t]));
    OP(@"tagged compare:", S(@"%ld", (long)[t compare:v]));
    OP(@"compare: a longer path", S(@"%ld", (long)[v compare:[[NSIndexPath indexPathWithIndex:1] indexPathByAddingIndex:7]]));
    OP(@"a heap path compare:", ({
        NSUInteger five[] = {1, 2, 3, 4, 5};
        S(@"%ld", (long)[[NSIndexPath indexPathWithIndexes:five length:5] compare:v]);
    }));
    OP(@"a heap path isEqual:", ({
        NSUInteger five[] = {1, 2, 3, 4, 5};
        B([[NSIndexPath indexPathWithIndexes:five length:5] isEqual:v]);
    }));
    OP(@"NSArray sortedArrayUsingSelector: compare:", val([[NSArray arrayWithObjects:[NSIndexPath indexPathWithIndex:9], v, [NSIndexPath indexPathWithIndex:0], nil] sortedArrayUsingSelector:@selector(compare:)]));
    OP(@"description without its address", ({
        NSString *d = [v description];
        NSRange r = [d rangeOfString:@"{"];
        r.location == NSNotFound ? d : [d substringFromIndex:r.location];
    }));
}

static void add_signature_ops(void)
{
    OP(@"numberOfArguments", S(@"%lu", (unsigned long)[v numberOfArguments]));
    OP(@"getArgumentTypeAtIndex: 0", S(@"%s", [v getArgumentTypeAtIndex:0]));
    OP(@"getArgumentTypeAtIndex: 1", S(@"%s", [v getArgumentTypeAtIndex:1]));
    OP(@"getArgumentTypeAtIndex: past the end", S(@"%s", [v getArgumentTypeAtIndex:7]));
    OP(@"methodReturnType", S(@"%s", [v methodReturnType]));
    OP(@"methodReturnLength", S(@"%lu", (unsigned long)[v methodReturnLength]));
    OP(@"frameLength", S(@"%lu", (unsigned long)[v frameLength]));
    OP(@"isOneway", B([v isOneway]));
    OP(@"isEqual: a heap signature", B([v isEqual:[NSMethodSignature signatureWithObjCTypes:"@@:@q"]]));
    OP(@"a heap signature isEqual:", B([[NSMethodSignature signatureWithObjCTypes:"@@:@q"] isEqual:v]));
    OP(@"equal signature made again isEqual:", B([[NSMethodSignature signatureWithObjCTypes:"v@:"] isEqual:v]));
    OP(@"NSInvocation invocationWithMethodSignature:", ({
        NSInvocation *inv = [NSInvocation invocationWithMethodSignature:v];
        S(@"%lu %@", (unsigned long)[[inv methodSignature] numberOfArguments], B([[inv methodSignature] isEqual:t]));
    }));
    OP(@"NSInvocation invoke", ({
        NSMutableArray *target = [NSMutableArray arrayWithObject:@"x"];
        NSInvocation *inv = [NSInvocation invocationWithMethodSignature:v];
        [inv setTarget:target];
        [inv setSelector:@selector(removeAllObjects)];
        [inv invoke];
        S(@"%lu", (unsigned long)[target count]);
    }));
    OP(@"equals what an object answers for a void method", B([[[NSMutableArray array] methodSignatureForSelector:@selector(removeAllObjects)] isEqual:v]));
}

static id make_set_range(void) { return [NSIndexSet indexSetWithIndexesInRange:NSMakeRange(1, 4)]; }
static id make_set_one(void) { return [NSIndexSet indexSetWithIndex:3]; }
static id make_set_two_ranges(void)
{
    NSMutableIndexSet *m = [NSMutableIndexSet indexSet];
    [m addIndex:1];
    [m addIndex:5];
    return [[m copy] autorelease];
}
static id make_set_empty(void) { return [NSIndexSet indexSet]; }

static const struct subject set_subjects[] = {
    {"index set 1-4", "NSIndexSet", 'i', make_set_range},
    {"index set 3", "NSIndexSet", 'i', make_set_one},
    {"index set 1 5", "NSIndexSet", 'i', make_set_two_ranges},
    {"index set, empty", "NSIndexSet", 'i', make_set_empty},
};

static NSMutableArray *letters(void)
{
    return [NSMutableArray arrayWithObjects:@"a", @"b", @"c", @"d", @"e", @"f", @"g", @"h", nil];
}

static NSArray *fillers(NSUInteger n)
{
    NSMutableArray *a = [NSMutableArray array];
    for (NSUInteger i = 0; i < n; i++)
        [a addObject:S(@"new%lu", (unsigned long)i)];
    return a;
}

static void add_index_set_ops(void)
{
    OP(@"isEqual: tagged", B([v isEqual:t]));
    OP(@"tagged isEqual:", B([t isEqual:v]));
    OP(@"isEqualToIndexSet: tagged", B([v isEqualToIndexSet:t]));
    OP(@"tagged isEqualToIndexSet:", B([t isEqualToIndexSet:v]));
    OP(@"containsIndexes:", S(@"%@ %@", B([[NSIndexSet indexSetWithIndexesInRange:NSMakeRange(0, 8)] containsIndexes:v]),
                              B([[NSIndexSet indexSetWithIndexesInRange:NSMakeRange(2, 2)] containsIndexes:v])));
    OP(@"removeIndexes:", ({
        NSMutableIndexSet *m = [NSMutableIndexSet indexSetWithIndexesInRange:NSMakeRange(0, 8)];
        [m removeIndexes:v];
        val(m);
    }));
    OP(@"NSArray objectsAtIndexes:", val([letters() objectsAtIndexes:v]));
    OP(@"NSArray enumerateObjectsAtIndexes:", ({
        NSMutableArray *seen = [NSMutableArray array];
        [letters() enumerateObjectsAtIndexes:v options:NSEnumerationReverse usingBlock:^(id o, NSUInteger i, BOOL *stop) {
            [seen addObject:S(@"%lu%@", (unsigned long)i, o)];
        }];
        val(seen);
    }));
    OP(@"copy", ({
        id c = [[v copy] autorelease];
        S(@"%@ %@ tagged=%d", cls(c), val(c), is_tagged(c));
    }));
    OP(@"mutableCopy", ({
        NSMutableIndexSet *m = [[v mutableCopy] autorelease];
        [m addIndex:40];
        S(@"%@ %@", cls(m), val(m));
    }));
    OP(@"dictionary keyed by tagged, looked up", val([[NSDictionary dictionaryWithObject:@"x" forKey:t] objectForKey:v]));
    OP(@"dictionary keyed by it, looked up by tagged", val([[NSDictionary dictionaryWithObject:@"x" forKey:v] objectForKey:t]));
    OP(@"NSMutableIndexSet addIndexes:", ({
        NSMutableIndexSet *m = [NSMutableIndexSet indexSetWithIndex:20];
        [m addIndexes:v];
        val(m);
    }));
    OP(@"NSIndexSet initWithIndexSet:", ({
        id c = [[[NSIndexSet alloc] initWithIndexSet:v] autorelease];
        S(@"%@ %@", cls(c), val(c));
    }));
    OP(@"NSMutableIndexSet initWithIndexSet:", ({
        id c = [[[NSMutableIndexSet alloc] initWithIndexSet:v] autorelease];
        S(@"%@ %@ tagged=%d", cls(c), val(c), is_tagged(c));
    }));
    OP(@"NSMutableArray removeObjectsAtIndexes:", ({
        NSMutableArray *a = letters();
        [a removeObjectsAtIndexes:v];
        val(a);
    }));
    OP(@"NSMutableArray insertObjects:atIndexes:", ({
        NSMutableArray *a = letters();
        [a insertObjects:fillers([t count]) atIndexes:v];
        val(a);
    }));
    OP(@"NSMutableArray replaceObjectsAtIndexes:withObjects:", ({
        NSMutableArray *a = letters();
        [a replaceObjectsAtIndexes:v withObjects:fillers([t count])];
        val(a);
    }));
    OP(@"NSOrderedSet objectsAtIndexes:", val([[NSOrderedSet orderedSetWithArray:letters()] objectsAtIndexes:v]));
    OP(@"secure archiving", ({
        NSError *e = nil;
        NSData *d = [NSKeyedArchiver archivedDataWithRootObject:v requiringSecureCoding:YES error:&e];
        d ? @"archived" : val(e);
    }));
    OP(@"secure archiving and reading back", ({
        NSError *e = nil;
        NSData *d = [NSKeyedArchiver archivedDataWithRootObject:v requiringSecureCoding:YES error:&e];
        id back = d ? [NSKeyedUnarchiver unarchivedObjectOfClass:[NSIndexSet class] fromData:d error:&e] : nil;
        back ? S(@"%@ equal=%@", val(back), B([back isEqual:t])) : val(e);
    }));
}

static NSMutableArray *op_expected;

static void expect(NSString *name, NSString *expected, op_block block)
{
    add(name, block);
    [op_expected addObject:expected];
}

static id tagged_string(void) { return [NSString stringWithUTF8String:"ab"]; }
static id tagged_number(int n) { return [NSNumber numberWithInt:n]; }
static id heap_string(void) { return [NSMutableString stringWithString:@"a heap string, not a tagged one"]; }

static NSArray *mixed_items(void)
{
    id items[] = {tagged_number(1), tagged_number(2), heap_string(), tagged_string()};
    return [NSArray arrayWithObjects:items count:4];
}

static NSString *enumerate(id collection)
{
    NSFastEnumerationState state;
    id buf[16];
    memset(&state, 0, sizeof state);
    memset(buf, 0, sizeof buf);
    NSUInteger n = [collection countByEnumeratingWithState:&state objects:buf count:16];
    int tagged = 0;
    for (NSUInteger i = 0; i < n; i++)
        tagged += is_tagged(state.itemsPtr[i]);
    return S(@"itemsPtr is %s, %lu items, %d tagged", state.itemsPtr == buf ? "the caller's buffer" : "its own storage", (unsigned long)n, tagged);
}

#define ENUM(name, storage, items, tagged, expr)                                                                         \
    expect(name, S(@"itemsPtr is %s, %d items, %d tagged", storage, items, tagged), ^NSString *(id v, id t) {            \
        id c = expr;                                                                                                     \
        return enumerate(c);                                                                                             \
    });                                                                                                                  \
    [op_classes addObject:[[^NSString *(void) { return cls(expr); } copy] autorelease]]

static NSMutableArray *op_classes;

#define OWN "its own storage"
#define CALLER "the caller's buffer"

static void add_enumeration_ops(void)
{
    ENUM(@"array literal", OWN, 4, 3, (@[tagged_number(1), tagged_number(2), heap_string(), tagged_string()]));
    ENUM(@"arrayWithObjects:count:", OWN, 4, 3, mixed_items());
    ENUM(@"array of one", OWN, 1, 1, [NSArray arrayWithObject:tagged_string()]);
    ENUM(@"mutable array", OWN, 4, 3, [NSMutableArray arrayWithArray:mixed_items()]);
    ENUM(@"copy of a mutable array", OWN, 4, 3, [[[NSMutableArray arrayWithArray:mixed_items()] copy] autorelease]);
    ENUM(@"JSONObjectWithData: of [1,2,3,\"ab\"]", OWN, 4, 4,
         [NSJSONSerialization JSONObjectWithData:[@"[1,2,3,\"ab\"]" dataUsingEncoding:NSUTF8StringEncoding] options:0 error:NULL]);
    ENUM(@"componentsSeparatedByString:", OWN, 3, 3, [[NSMutableString stringWithString:@"a,b,c"] componentsSeparatedByString:@","]);
    ENUM(@"allKeys", OWN, 1, 1, [[NSDictionary dictionaryWithObject:heap_string() forKey:tagged_string()] allKeys]);
    ENUM(@"allValues", OWN, 1, 1, [[NSDictionary dictionaryWithObject:tagged_number(7) forKey:@"k"] allValues]);
    ENUM(@"property list array", OWN, 4, 3, ({
        NSData *d = [NSPropertyListSerialization dataWithPropertyList:mixed_items() format:NSPropertyListBinaryFormat_v1_0 options:0 error:NULL];
        [NSPropertyListSerialization propertyListWithData:d options:0 format:NULL error:NULL];
    }));
    ENUM(@"ordered set", OWN, 4, 3, [NSOrderedSet orderedSetWithArray:mixed_items()]);
    ENUM(@"dictionary", CALLER, 2, 2, ([NSDictionary dictionaryWithObjectsAndKeys:heap_string(), tagged_string(), heap_string(), tagged_number(1), nil]));
    ENUM(@"mutable dictionary", CALLER, 2, 2, ([NSMutableDictionary dictionaryWithObjectsAndKeys:heap_string(), tagged_string(), heap_string(), tagged_number(1), nil]));
    ENUM(@"set", CALLER, 4, 3, [NSSet setWithArray:mixed_items()]);
    ENUM(@"mutable set", CALLER, 4, 3, [NSMutableSet setWithArray:mixed_items()]);
}

static void add_weak_ops(void)
{
    expect(@"a new box", @"heap, count 1", ^NSString *(id v, id t) {
        OcerzTaggedBox *box = [OcerzTaggedBox boxFor:tagged_string()];
        return S(@"%s, count %lu", is_tagged(box) ? "tagged" : "heap", (unsigned long)[box retainCount]);
    });
    expect(@"retain and release count on the box", @"2 3 2 1, the tagged value is untouched", ^NSString *(id v, id t) {
        id value = tagged_string();
        OcerzTaggedBox *box = [OcerzTaggedBox boxFor:value];
        [box retain];
        NSUInteger a = [box retainCount];
        objc_retain(box);
        NSUInteger b = [box retainCount];
        objc_release(box);
        NSUInteger c = [box retainCount];
        [box release];
        NSUInteger d = [box retainCount];
        return S(@"%lu %lu %lu %lu, the tagged value is %s", (unsigned long)a, (unsigned long)b, (unsigned long)c, (unsigned long)d,
                 box->tagged == value && [box isEqual:value] ? "untouched" : "changed");
    });
    expect(@"CFRetain and CFRelease count on the box", @"2 1", ^NSString *(id v, id t) {
        OcerzTaggedBox *box = [OcerzTaggedBox boxFor:tagged_string()];
        CFRetain((CFTypeRef)box);
        NSUInteger a = [box retainCount];
        CFRelease((CFTypeRef)box);
        return S(@"%lu %lu", (unsigned long)a, (unsigned long)[box retainCount]);
    });
    expect(@"autorelease is paid when the pool drains", @"2 before, 1 after", ^NSString *(id v, id t) {
        OcerzTaggedBox *box = [OcerzTaggedBox boxFor:tagged_string()];
        NSUInteger before;
        @autoreleasepool {
            [[box retain] autorelease];
            before = [box retainCount];
        }
        return S(@"%lu before, %lu after", (unsigned long)before, (unsigned long)[box retainCount]);
    });
    expect(@"objc_storeWeak takes a box", @"stored the box, count 1", ^NSString *(id v, id t) {
        OcerzTaggedBox *box = [OcerzTaggedBox boxFor:tagged_string()];
        id slot = nil;
        id stored = objc_storeWeak(&slot, box);
        return S(@"stored %s, count %lu", stored == box && slot == box ? "the box" : "something else", (unsigned long)[box retainCount]);
    });
    expect(@"objc_loadWeakRetained finds a live box", @"the same box, count 2, then 1", ^NSString *(id v, id t) {
        OcerzTaggedBox *box = [OcerzTaggedBox boxFor:tagged_string()];
        id slot = nil;
        objc_storeWeak(&slot, box);
        id found = objc_loadWeakRetained(&slot);
        NSUInteger held = [box retainCount];
        [found release];
        return S(@"%s, count %lu, then %lu", found == box ? "the same box" : "another object", (unsigned long)held, (unsigned long)[box retainCount]);
    });
    expect(@"objc_loadWeak finds a live box", @"the same box, count 1 after the pool", ^NSString *(id v, id t) {
        OcerzTaggedBox *box = [OcerzTaggedBox boxFor:tagged_string()];
        id slot = nil;
        id found;
        objc_storeWeak(&slot, box);
        @autoreleasepool {
            found = objc_loadWeak(&slot);
        }
        return S(@"%s, count %lu after the pool", found == box ? "the same box" : "another object", (unsigned long)[box retainCount]);
    });
    expect(@"the slot reads nil after the last release", @"1 dealloc, nil, nil", ^NSString *(id v, id t) {
        OcerzTaggedBox *box = [OcerzTaggedBox boxFor:tagged_string()];
        id slot = nil;
        objc_storeWeak(&slot, box);
        [box release];
        id retained = objc_loadWeakRetained(&slot);
        id plain = objc_loadWeak(&slot);
        return S(@"%d dealloc, %s, %s", box_deallocs, retained ? "an object" : "nil", plain ? "an object" : "nil");
    });
    expect(@"a reference from the table keeps the box alive", @"0 deallocs while held, 1 after, then nil", ^NSString *(id v, id t) {
        OcerzTaggedBox *box = [OcerzTaggedBox boxFor:tagged_string()];
        id slot = nil;
        objc_storeWeak(&slot, box);
        id found = objc_loadWeakRetained(&slot);
        [box release];
        int during = box_deallocs;
        BOOL usable = [found isEqual:tagged_string()];
        [found release];
        return S(@"%d deallocs while held, %d after, then %s", during, box_deallocs, usable && !objc_loadWeakRetained(&slot) ? "nil" : "wrong");
    });
    expect(@"two slots, one box", @"both find it, both nil after", ^NSString *(id v, id t) {
        OcerzTaggedBox *box = [OcerzTaggedBox boxFor:tagged_number(7)];
        id first = nil, second = nil;
        objc_storeWeak(&first, box);
        objc_storeWeak(&second, box);
        id a = objc_loadWeakRetained(&first), b = objc_loadWeakRetained(&second);
        BOOL both = a == box && b == box && [box retainCount] == 3;
        [a release];
        [b release];
        [box release];
        return S(@"%s, %s", both ? "both find it" : "not both", !objc_loadWeakRetained(&first) && !objc_loadWeakRetained(&second) ? "both nil after" : "still set");
    });
    expect(@"a slot is emptied and reused", @"nil, then the second box", ^NSString *(id v, id t) {
        OcerzTaggedBox *one = [OcerzTaggedBox boxFor:tagged_number(7)], *two = [OcerzTaggedBox boxFor:tagged_number(7)];
        id slot = nil;
        objc_storeWeak(&slot, one);
        objc_storeWeak(&slot, nil);
        id none = objc_loadWeakRetained(&slot);
        objc_storeWeak(&slot, two);
        id found = objc_loadWeakRetained(&slot);
        NSString *r = S(@"%s, then %s", none ? "an object" : "nil", found == two ? "the second box" : "something else");
        [found release];
        objc_destroyWeak(&slot);
        return r;
    });
    expect(@"a box that counts for itself is not counted by objc_loadWeakRetained", @"the same box, its own count still 1", ^NSString *(id v, id t) {
        OcerzCountingBox *box = [OcerzCountingBox boxFor:tagged_string()];
        box->own = 1;
        id slot = nil;
        objc_storeWeak(&slot, box);
        id found = objc_loadWeakRetained(&slot);
        NSString *r = S(@"%s, its own count still %ld", found == box ? "the same box" : "another object", box->own);
        objc_storeWeak(&slot, nil);
        return r;
    });
    expect(@"releasing that reference frees a box its owner still holds", @"1 dealloc with the owner's reference outstanding", ^NSString *(id v, id t) {
        OcerzCountingBox *box = [OcerzCountingBox boxFor:tagged_string()];
        box->own = 1;
        id slot = nil;
        objc_storeWeak(&slot, box);
        id found = objc_loadWeakRetained(&slot);
        objc_storeWeak(&slot, nil);
        [found release];
        return S(@"%d dealloc with the owner's reference outstanding", box_deallocs);
    });
}

static void add_forward_ops(void)
{
    expect(@"forwardingTargetForSelector: reaches an NSTaggedPointerString", @"2 \"AB\"", ^NSString *(id v, id t) {
        OcerzTaggedBox *box = [OcerzTaggedBox boxFor:tagged_string()];
        return S(@"%lu %@", (unsigned long)[(id)box length], val([(id)box uppercaseString]));
    });
    expect(@"forwardingTargetForSelector: reaches a tagged number, date, index path and signature", @"42 100000000.000000 3 2", ^NSString *(id v, id t) {
        id number = [OcerzTaggedBox boxFor:make_int()], date = [OcerzTaggedBox boxFor:make_date_whole()];
        id path = [OcerzTaggedBox boxFor:make_path_one()], signature = [OcerzTaggedBox boxFor:make_signature()];
        return S(@"%d %.6f %lu %lu", [number intValue], [date timeIntervalSinceReferenceDate], (unsigned long)[path indexAtPosition:0],
                 (unsigned long)[signature numberOfArguments]);
    });
    expect(@"forwardingTargetForSelector: does not reach an NSIndirectTaggedPointerString", @"<exception NSInvalidArgumentException>", ^NSString *(id v, id t) {
        OcerzTaggedBox *box = [OcerzTaggedBox boxFor:make_indirect_string()];
        box->by_invocation = NO;
        return S(@"%lu", (unsigned long)[(id)box length]);
    });
    expect(@"the same message sent to the NSIndirectTaggedPointerString itself", @"YES 42", ^NSString *(id v, id t) {
        id value = make_indirect_string();
        return S(@"%@ %lu", B([value respondsToSelector:@selector(length)]), (unsigned long)[value length]);
    });
    expect(@"forwardInvocation: reaches an NSIndirectTaggedPointerString", @"42 \"COUNTBYENUMERATINGWITHSTATE:OBJECTS:COUNT:\"", ^NSString *(id v, id t) {
        OcerzTaggedBox *box = [OcerzTaggedBox boxFor:make_indirect_string()];
        return S(@"%lu %@", (unsigned long)[(id)box length], val([(id)box uppercaseString]));
    });
    expect(@"forwardInvocation: carries a structure result and a buffer argument", @"7+7 636f756e74", ^NSString *(id v, id t) {
        OcerzTaggedBox *box = [OcerzTaggedBox boxFor:make_indirect_string()];
        unichar buf[5] = {0};
        [(id)box getCharacters:buf range:NSMakeRange(0, 5)];
        char narrow[5];
        for (int i = 0; i < 5; i++)
            narrow[i] = (char)buf[i];
        return S(@"%@ %@", range([(id)box rangeOfString:@"Enumera"]), hex(narrow, 5));
    });
}

struct known {
    const char *subject;
    const char *op;
    const char *tagged;
    const char *box;
    int moves;
};

static const struct known known[] = {
    {"string from a selector", "stringByAppendingFormat: keeps its argument", "YES", "NO", 0},
    {"string from a selector", "stringWithString:", "NSIndirectTaggedPointerString \"countByEnumeratingWithState:objects:count:\"", "__NSCFString \"countByEnumeratingWithState:objects:count:\"", 0},
    {"string from a selector", "NSURL URLWithString:", "url(countByEnumeratingWithState:objects:count:)", "<signal 5>", 1},
    {"string from a selector", "characterSetWithCharactersInString:", "YES", "<signal 5>", 1},
    {"number ", "CFCopyDescription is the tagged one", "YES", "NO", 0},
    {"number int 42", "CFNumberGetType", "3", "9", 0},
    {"number int -1", "CFNumberGetType", "3", "9", 0},
    {"number char 7", "CFNumberGetType", "1", "7", 0},
    {"number short -300", "CFNumberGetType", "2", "8", 0},
    {"number long long 2^40", "CFNumberGetType", "4", "11", 0},
    {"number unsigned long 5", "CFNumberGetType", "4", "11", 0},
    {"number double 2.0", "CFNumberGetType", "6", "13", 0},
    {"number double -3.0", "CFNumberGetType", "6", "13", 0},
    {"number double 1e15", "CFNumberGetType", "6", "13", 0},
    {"number float 3.0", "CFNumberGetType", "5", "12", 0},
    {"method signature v@:", "isEqual: itself", "YES", "<signal 11>", 0},
    {"method signature v@:", "tagged isEqual:", "YES", "<signal 11>", 0},
    {"method signature v@:", "CFEqual from tagged", "YES", "<signal 11>", 0},
    {"method signature v@:", "NSArray of it containsObject: tagged", "YES", "<signal 11>", 0},
    {"method signature v@:", "NSSet of it member: tagged", "YES", "<signal 11>", 0},
    {"method signature v@:", "NSMutableSet add both", "1", "<signal 11>", 0},
    {"method signature v@:", "NSCountedSet countForObject:", "2", "<signal 11>", 0},
    {"method signature v@:", "CFDictionary keyed by tagged, looked up", "\"x\"", "<signal 11>", 0},
    {"method signature v@:", "CFSet contains", "YES", "<signal 11>", 0},
    {"method signature v@:", "NSCache keyed by tagged", "\"x\"", "<signal 11>", 0},
    {"method signature v@:", "NSPredicate tagged == it", "YES", "<signal 11>", 0},
    {"method signature v@:", "a heap signature isEqual:", "NO", "<signal 11>", 0},
    {"method signature v@:", "equal signature made again isEqual:", "YES", "<signal 11>", 0},
    {"method signature v@:", "equals what an object answers for a void method", "YES", "<signal 11>", 0},
    {NULL, NULL, NULL, NULL, 0},
};

enum { SUITE_BOX, SUITE_INDEXSET, SUITE_ENUM, SUITE_WEAK, SUITE_FORWARD, SUITE_COUNT };
static const char *const suite_names[SUITE_COUNT] = {"box", "indexset", "enum", "weak", "forward"};

static void put(int fd, NSString *s)
{
    const char *c = [s UTF8String];
    if (!c)
        c = "<not UTF-8>";
    (void)!write(fd, c, strlen(c));
}

static void child(int fd, int suite, int subject, int side, int op)
{
    @autoreleasepool {
        const struct subject *sub = NULL;
        id t = nil, v = nil;
        op_names = [NSMutableArray array];
        op_blocks = [NSMutableArray array];
        op_expected = [NSMutableArray array];
        op_classes = [NSMutableArray array];
        if (suite == SUITE_BOX || suite == SUITE_INDEXSET) {
            size_t n = suite == SUITE_BOX ? sizeof box_subjects / sizeof box_subjects[0] : sizeof set_subjects / sizeof set_subjects[0];
            if ((size_t)subject >= n)
                _exit(4);
            sub = suite == SUITE_BOX ? &box_subjects[subject] : &set_subjects[subject];
            t = sub->make();
            put(fd, S(@"%s%c", sub->name, SEP));
            if (!is_tagged(t) || strcmp(object_getClassName(t), sub->class_name)) {
                put(fd, S(@"<setup>%c%s %s where a tagged %s was expected", SEP, is_tagged(t) ? "tagged" : "heap", object_getClassName(t), sub->class_name));
                _exit(0);
            }
            if (suite == SUITE_INDEXSET) {
                v = side ? [[[NSMutableIndexSet alloc] initWithIndexSet:t] autorelease] : t;
                if (side && (is_tagged(v) || ![v isKindOfClass:[NSIndexSet class]])) {
                    put(fd, S(@"<setup>%c%s %s where a heap index set was expected", SEP, is_tagged(v) ? "tagged" : "heap", object_getClassName(v)));
                    _exit(0);
                }
                add_index_set_ops();
            } else {
                v = side ? [OcerzTaggedBox boxFor:t] : t;
                add_common_ops(sub->kind);
                switch (sub->kind) {
                case 's': add_string_ops(); break;
                case 'n': add_number_ops(); break;
                case 'd': add_date_ops(); break;
                case 'p': add_index_path_ops(); break;
                default: add_signature_ops(); break;
                }
            }
        } else {
            if (subject > 0)
                _exit(4);
            put(fd, S(@"%s%c", suite_names[suite], SEP));
            if (suite == SUITE_ENUM)
                add_enumeration_ops();
            else if (suite == SUITE_WEAK)
                add_weak_ops();
            else
                add_forward_ops();
        }
        if ((NSUInteger)op >= [op_blocks count])
            _exit(3);
        put(fd, S(@"%@%c", [op_names objectAtIndex:(NSUInteger)op], SEP));
        NSString *result;
        alarm(20);
        @try {
            @autoreleasepool {
                result = [((op_block)[op_blocks objectAtIndex:(NSUInteger)op])(v, t) retain];
            }
        } @catch (NSException *e) {
            result = S(@"<exception %@>", [e name]);
        }
        alarm(0);
        put(fd, result ? result : @"nil");
        if (suite != SUITE_BOX && suite != SUITE_INDEXSET) {
            put(fd, S(@"%c%@", SEP, [op_expected objectAtIndex:(NSUInteger)op]));
            if (suite == SUITE_ENUM)
                put(fd, S(@"%c%@", SEP, ((NSString * (^)(void))[op_classes objectAtIndex:(NSUInteger)op])()));
        }
    }
    _exit(0);
}

static int verbose;

struct answer {
    int status;
    char text[1 << 16];
    char *field[5];
    int fields;
};

static void run(struct answer *a, int suite, int subject, int side, int op)
{
    int fds[2];
    size_t len = 0;
    memset(a->field, 0, sizeof a->field);
    a->fields = 0;
    if (pipe(fds)) {
        perror("pipe");
        exit(2);
    }
    fflush(stdout);
    pid_t pid = fork();
    if (pid < 0) {
        perror("fork");
        exit(2);
    }
    if (pid == 0) {
        close(fds[0]);
        if (!verbose) {
            int null = open("/dev/null", O_WRONLY);
            if (null >= 0)
                dup2(null, 2);
        }
        child(fds[1], suite, subject, side, op);
    }
    close(fds[1]);
    for (;;) {
        ssize_t n = read(fds[0], a->text + len, sizeof a->text - 1 - len);
        if (n <= 0)
            break;
        len += (size_t)n;
    }
    close(fds[0]);
    a->text[len] = 0;
    waitpid(pid, &a->status, 0);
    char *p = a->text;
    while (a->fields < 5) {
        a->field[a->fields++] = p;
        p = strchr(p, SEP);
        if (!p)
            break;
        *p++ = 0;
    }
}

static const char *result_of(struct answer *a, char *buf, size_t size)
{
    if (WIFSIGNALED(a->status)) {
        snprintf(buf, size, "<signal %d>", WTERMSIG(a->status));
        return buf;
    }
    if (WEXITSTATUS(a->status)) {
        snprintf(buf, size, "<exit %d>", WEXITSTATUS(a->status));
        return buf;
    }
    return a->fields > 2 ? a->field[2] : "<no answer>";
}

static int ended(const struct answer *a, int code) { return WIFEXITED(a->status) && WEXITSTATUS(a->status) == code; }

static int total, agreed, pinned, failed;

static void fail(const char *subject, const char *op, const char *what, const char *left, const char *right)
{
    failed++;
    printf("FAIL %s: %s: %s\n     %s\n     %s\n", subject, op, what, left, right);
}

static const struct known *find_known(const char *subject, const char *op)
{
    for (const struct known *k = known; k->subject; k++)
        if (!strncmp(k->subject, subject, strlen(k->subject)) && !strcmp(k->op, op))
            return k;
    return NULL;
}

static void compare_suite(int suite)
{
    static struct answer a, b;
    static char subject[256], op[256];
    const char *other = suite == SUITE_BOX ? "box" : "heap set";
    for (int s = 0;; s++) {
        for (int i = 0;; i++) {
            char abuf[32], bbuf[32];
            run(&a, suite, s, 0, i);
            if (ended(&a, 4))
                return;
            if (ended(&a, 3))
                break;
            run(&b, suite, s, 1, i);
            snprintf(subject, sizeof subject, "%s", a.field[0]);
            snprintf(op, sizeof op, "%s", a.fields > 1 ? a.field[1] : "?");
            const char *ra = result_of(&a, abuf, sizeof abuf), *rb = result_of(&b, bbuf, sizeof bbuf);
            if (!strcmp(op, "<setup>") || (b.fields > 1 && !strcmp(b.field[1], "<setup>"))) {
                total++;
                fail(subject, "setup", "the value is not what this test is about", ra, rb);
                break;
            }
            total++;
            const struct known *k = find_known(subject, op);
            if (k) {
                if (!strcmp(ra, k->tagged) && !strcmp(rb, k->box)) {
                    pinned++;
                    if (verbose)
                        printf("known %s: %s: tagged %s, %s %s\n", subject, op, ra, other, rb);
                } else if (k->moves && !strcmp(ra, k->tagged) && !strcmp(rb, ra)) {
                    agreed++;
                    if (verbose)
                        printf("ok    %s: %s: %s (differs on another macOS)\n", subject, op, ra);
                } else {
                    fail(subject, op, "a known difference changed", ra, rb);
                }
            } else if (!strcmp(ra, rb)) {
                agreed++;
                if (verbose)
                    printf("ok    %s: %s: %s\n", subject, op, ra);
            } else {
                fail(subject, op, "the tagged value (first) and its stand-in (second) differ", ra, rb);
            }
        }
    }
}

static void expect_suite(int suite)
{
    static struct answer a;
    for (int i = 0;; i++) {
        char abuf[32];
        run(&a, suite, 0, 0, i);
        if (ended(&a, 3) || ended(&a, 4))
            return;
        const char *op = a.fields > 1 ? a.field[1] : "?";
        const char *ra = result_of(&a, abuf, sizeof abuf);
        const char *want = a.fields > 3 ? a.field[3] : "<no expectation>";
        total++;
        if (!strcmp(ra, want)) {
            agreed++;
            if (verbose || suite == SUITE_ENUM)
                printf("ok    %s: %s: %s%s%s%s\n", suite_names[suite], op, ra, a.fields > 4 ? " (" : "", a.fields > 4 ? a.field[4] : "", a.fields > 4 ? ")" : "");
        } else {
            fail(suite_names[suite], op, "measured (first) is not what is pinned (second)", ra, want);
        }
    }
}

int main(int argc, char **argv)
{
    int selected[SUITE_COUNT] = {0}, any = 0, bad = 0;
    for (int i = 1; i < argc; i++) {
        int found = 0;
        if (!strcmp(argv[i], "-v")) {
            verbose = 1;
            continue;
        }
        for (int s = 0; s < SUITE_COUNT; s++)
            if (!strcmp(argv[i], suite_names[s]))
                selected[s] = any = found = 1;
        if (!found) {
            fprintf(stderr, "usage: %s [-v] [box|indexset|enum|weak|forward ...]\n", argv[0]);
            return 2;
        }
    }
    for (int s = 0; s < SUITE_COUNT; s++) {
        if (any && !selected[s])
            continue;
        int before_total = total, before_agreed = agreed, before_pinned = pinned, before_failed = failed;
        if (s == SUITE_BOX || s == SUITE_INDEXSET)
            compare_suite(s);
        else
            expect_suite(s);
        printf("%s: %d operations, %d as expected, %d known differences, %d failed\n", suite_names[s], total - before_total,
               agreed - before_agreed, pinned - before_pinned, failed - before_failed);
        if (total == before_total)
            bad = 1;
    }
    printf("tagged pointer equivalence: %d passed, %d failed\n", agreed + pinned, failed);
    return failed || bad ? 1 : 0;
}
