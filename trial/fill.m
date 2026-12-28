// Puts a text into a field, one step after the other, and shows what the field says of it. It never merges.
// fill <pid> <title of the window, or -> <name of the field> <text> <steps>
// The steps: f gives it the keys, u takes them away, v sets the value, a marks all of its text, s replaces what is
// marked, c confirms, b gives the keys back to what had them, w waits, r reads, k tells whether the field has the keys,
// K waits until it has them, and V until it holds the text, 3 s at most.
// x replaces its whole text by the question AXReplaceRangeWithText, m marks four letters after the fifth, and P puts the
// value again and again for half a second, each time with a look at who has the keys.
// Instead of its name a field can be described by what it holds, "=<text>", or by its role, "#<role>".
// fill <pid> <title or -> <name of the element> says : prints the texts in an element.
// fill <pid> <title or -> <name of the element> press : presses it.
// fill <pid> <title or -> <name of the element> asks : the names of what it can be asked with more than a name.
// fill <pid> <title or -> <name of a page> search : what it finds of its fields by one question, and who has the keys.
// fill <pid> <title or -> - cursors : what each field of the window says of the cursor.
#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>

static double now(void) { return clock_gettime_nsec_np(CLOCK_UPTIME_RAW) / 1e6; }
static void say(NSString *line) { puts(line.UTF8String); fflush(stdout); }

static id ask(id element, NSString *name) {
    CFTypeRef value = NULL;
    if (element == nil) return nil;
    return AXUIElementCopyAttributeValue((__bridge AXUIElementRef)element, (__bridge CFStringRef)name, &value) == 0 ? CFBridgingRelease(value) : nil;
}

static AXError set(id element, NSString *name, id value) {
    return AXUIElementSetAttributeValue((__bridge AXUIElementRef)element, (__bridge CFStringRef)name, (__bridge CFTypeRef)value);
}

static NSString *text(id value) {
    if (value == nil) return @"nothing";
    NSString *all = [[value description] stringByReplacingOccurrencesOfString:@"\n" withString:@"\\n"];
    return [NSString stringWithFormat:@"'%@'", all.length > 50 ? [all substringToIndex:50] : all];
}

static NSString *marked(id element) {
    id box = ask(element, @"AXSelectedTextRange");
    CFRange range = { -1, -1 };
    if (box == nil || !AXValueGetValue((__bridge AXValueRef)box, kAXValueTypeCFRange, &range)) return @"none";
    return [NSString stringWithFormat:@"%ld+%ld", range.location, range.length];
}

static NSString *who(id element) {
    if (element == nil) return @"nothing";
    NSString *name = @"";
    for (NSString *each in @[ @"AXDOMIdentifier", @"AXDescription", @"AXTitle", @"AXPlaceholderValue", @"AXIdentifier" ]) {
        id value = ask(element, each);
        if ([value isKindOfClass:[NSString class]] && [value length] > 0) { name = value; break; }
    }
    return [NSString stringWithFormat:@"%@ '%@'", ask(element, @"AXRole"), name];
}

static id find(id window, NSString *wanted) {
    NSMutableArray *queue = [NSMutableArray arrayWithObject:window];
    NSString *other = wanted.length > 1 ? [wanted substringFromIndex:1] : @"";
    for (NSUInteger at = 0; at < queue.count && at < 4000; at += 1) {
        if ([wanted hasPrefix:@"="] && [ask(queue[at], @"AXValue") isEqual:other] && ![ask(queue[at], @"AXRole") isEqual:@"AXStaticText"]) return queue[at];
        if ([wanted hasPrefix:@"#"] && ([ask(queue[at], @"AXRole") isEqual:other] || [ask(queue[at], @"AXSubrole") isEqual:other])) return queue[at];
        for (NSString *name in @[ @"AXDOMIdentifier", @"AXDescription", @"AXTitle", @"AXPlaceholderValue", @"AXIdentifier" ]) {
            id value = ask(queue[at], name);
            NSString *role = [value isEqual:wanted] ? ask(queue[at], @"AXRole") : nil;
            if (role != nil && ![role isEqualToString:@"AXStaticText"]) return queue[at];
        }
        NSArray *holds = ask(queue[at], @"AXChildren");
        if (holds.count > 0) [queue addObjectsFromArray:holds];
    }
    return nil;
}

static void collect(id element, NSMutableString *all, NSUInteger depth) {
    if ([ask(element, @"AXRole") isEqual:@"AXStaticText"]) [all appendFormat:@"%@", ask(element, @"AXValue") ?: @""];
    if (depth < 8) for (id child in ask(element, @"AXChildren")) collect(child, all, depth + 1);
}

static id asked(id element, NSString *name, id with, AXError *error) {
    CFTypeRef answer = NULL;
    *error = AXUIElementCopyParameterizedAttributeValue((__bridge AXUIElementRef)element, (__bridge CFStringRef)name, (__bridge CFTypeRef)with, &answer);
    return *error == 0 ? CFBridgingRelease(answer) : nil;
}

static id range(CFIndex from, CFIndex length) {
    CFRange all = CFRangeMake(from, length);
    return CFBridgingRelease(AXValueCreate(kAXValueTypeCFRange, &all));
}

static CFIndex long_(id field) {
    id count = ask(field, @"AXNumberOfCharacters"), has = ask(field, @"AXValue");
    return [count isKindOfClass:[NSNumber class]] ? [count integerValue] : [has isKindOfClass:[NSString class]] ? (CFIndex)[has length] : 0;
}

static void cursors(id window) {
    NSMutableArray *queue = [NSMutableArray arrayWithObject:window];
    for (NSUInteger at = 0; at < queue.count && at < 4000; at += 1) {
        id each = queue[at];
        if ([@[ @"AXTextField", @"AXTextArea", @"AXComboBox" ] containsObject:ask(each, @"AXRole") ?: @""])
            say([NSString stringWithFormat:@"    %@ holds %@: focused %@, marked %@ (%@), at line %@, sees %@, %@ letters, page name %@", who(each), text(ask(each, @"AXValue")), ask(each, @"AXFocused"), marked(each), text(ask(each, @"AXSelectedText")), ask(each, @"AXInsertionPointLineNumber"), text(ask(each, @"AXVisibleCharacterRange")), ask(each, @"AXNumberOfCharacters"), text(ask(each, @"AXDOMIdentifier"))]);
        NSArray *holds = ask(each, @"AXChildren");
        if (holds.count > 0) [queue addObjectsFromArray:holds];
    }
}

static void search(id page) {
    for (NSString *key in @[ @"AXTextFieldSearchKey", @"AXKeyboardFocusableSearchKey", @"AXControlSearchKey" ]) {
        AXError error = 0;
        double from = now();
        NSArray *found = asked(page, @"AXUIElementsForSearchPredicate", @{ @"AXSearchKey": key, @"AXDirection": @"AXDirectionNext", @"AXResultsLimit": @256 }, &error);
        double answered = now();
        NSMutableArray *have = [NSMutableArray array], *names = [NSMutableArray array];
        BOOL isList = [found isKindOfClass:[NSArray class]];
        if (isList) for (id each in found) if ([ask(each, @"AXFocused") boolValue]) [have addObject:each];
        double looked = now();
        if (isList) for (id each in found) [names addObject:who(each)];
        NSMutableArray *keys = [NSMutableArray array];
        for (id each in have) [keys addObject:[NSString stringWithFormat:@"%@ (%@)", who(each), marked(each)]];
        say([NSString stringWithFormat:@"  %@: %d, %lu in %.1f ms, who has the keys in %.1f ms: %@", key, error, isList ? (unsigned long)found.count : 0, answered - from, looked - answered, [keys componentsJoinedByString:@", "]]);
        say([NSString stringWithFormat:@"    %@", [names componentsJoinedByString:@", "]]);
    }
}

int main(int count, const char **arguments) {
    @autoreleasepool {
        id app = CFBridgingRelease(AXUIElementCreateApplication(atoi(arguments[1])));
        AXUIElementSetMessagingTimeout((__bridge AXUIElementRef)app, 5);
        NSString *title = @(arguments[2]), *name = @(arguments[3]), *put = @(arguments[4]);
        if ([put isEqualToString:@"sheets"]) {
            for (id each in ask(app, @"AXWindows")) for (id held in ask(each, @"AXChildren")) if ([ask(held, @"AXRole") isEqual:@"AXSheet"]) {
                NSMutableString *all = [NSMutableString string]; collect(held, all, 0);
                say([NSString stringWithFormat:@"  a sheet on %@ says: %@", text(ask(each, @"AXTitle")), [all stringByReplacingOccurrencesOfString:@"\n" withString:@" "]]);
            }
            return 0;
        }
        if ([put isEqualToString:@"enhance"]) { say([NSString stringWithFormat:@"  asked for more: %d", set(app, @"AXEnhancedUserInterface", @YES)]); return 0; }
        id window = nil;
        for (id each in ask(app, @"AXWindows")) if ([title isEqualToString:@"-"] || [ask(each, @"AXTitle") isEqual:title]) { window = each; break; }
        if (window == nil) { say(@"  no such window"); return 1; }
        if ([put isEqualToString:@"cursors"]) { cursors(window); return 0; }
        id field = find(window, name);
        if (field == nil) { say([NSString stringWithFormat:@"  no %@", name]); return 1; }
        AXUIElementSetMessagingTimeout((__bridge AXUIElementRef)field, 3);
        if ([put isEqualToString:@"search"]) { search(field); return 0; }
        if ([put isEqualToString:@"asks"]) {
            CFArrayRef names = NULL;
            AXError error = AXUIElementCopyParameterizedAttributeNames((__bridge AXUIElementRef)field, &names);
            say([NSString stringWithFormat:@"  %@ can be asked (%d): %@", who(field), error, [(NSArray *)CFBridgingRelease(names) componentsJoinedByString:@" "]]);
            return 0;
        }
        if ([put isEqualToString:@"names"]) { say([NSString stringWithFormat:@"  %@ %@ names the file %@ at %@", ask(field, @"AXRole"), text(ask(field, @"AXValue")), text(ask(field, @"AXFilename")), text(ask(field, @"AXURL"))]); return 0; }
        if ([put isEqualToString:@"says"]) { NSMutableString *all = [NSMutableString string]; collect(field, all, 0); say([NSString stringWithFormat:@"    > %@", all]); return 0; }
        if ([put isEqualToString:@"press"]) { say([NSString stringWithFormat:@"  press %@: %d", name, AXUIElementPerformAction((__bridge AXUIElementRef)field, kAXPressAction)]); return 0; }
        id before = ask(app, @"AXFocusedUIElement"), beside = ask(before, @"AXSelectedTextRange");
        NSMutableString *line = [NSMutableString stringWithFormat:@"  %s %@ from %@, keys at %@ (%@):", arguments[5], who(field), text(ask(field, @"AXValue")), who(before), marked(before)];
        BOOL isNumber = [ask(field, @"AXValue") isKindOfClass:[NSNumber class]];
        for (const char *step = arguments[5]; *step; step += 1) {
            double from = now();
            AXError error = 0;
            if (*step == 'f') error = set(field, @"AXFocused", @YES);
            else if (*step == 'u') error = set(field, @"AXFocused", @NO);
            else if (*step == 'v') error = set(field, @"AXValue", isNumber ? (id)@(put.doubleValue) : put);
            else if (*step == 'a') {
                NSString *has = ask(field, @"AXValue");
                CFRange all = CFRangeMake(0, [has isKindOfClass:[NSString class]] ? (CFIndex)has.length : 0);
                error = set(field, @"AXSelectedTextRange", CFBridgingRelease(AXValueCreate(kAXValueTypeCFRange, &all)));
            } else if (*step == 's') error = set(field, @"AXSelectedText", put);
            else if (*step == 'c') error = AXUIElementPerformAction((__bridge AXUIElementRef)field, CFSTR("AXConfirm"));
            else if (*step == 'b') { error = before ? set(before, @"AXFocused", @YES) : 1; if (beside) set(before, @"AXSelectedTextRange", beside); }
            else if (*step == 'x') {
                id answer = asked(field, @"AXReplaceRangeWithText", @{ @"AXReplacementRange": range(0, long_(field)), @"AXReplacementText": put, @"AXReplacementString": put }, &error);
                [line appendFormat:@" (answers %@)", text(answer)];
            }
            else if (*step == 'X') {
                id answer = asked(field, @"AXReplaceRangeWithText", @{ @"AXReplacementRange": range(0, long_(field)), @"AXReplacementText": put }, &error);
                [line appendFormat:@" (answers %@)", text(answer)];
            }
            else if (*step == 'm') error = set(field, @"AXSelectedTextRange", range(5, 4));
            else if (*step == 'P') {
                NSUInteger nth = 0;
                for (; now() - from < 500; nth += 1) { set(field, @"AXFocused", @YES); if ([ask(field, @"AXFocused") boolValue]) set(field, @"AXValue", put); }
                [line appendFormat:@" (%lu times)", (unsigned long)nth];
            }
            else if (*step == 'w') usleep(150000);
            else if (*step == 't') { // A space and a backspace, to the app itself.
                pid_t to = atoi(arguments[1]);
                for (int nth = 0; nth < 2; nth += 1) for (int down = 1; down >= 0; down -= 1) {
                    CGEventRef key = CGEventCreateKeyboardEvent(NULL, nth ? 51 : 49, down);
                    CGEventPostToPid(to, key); CFRelease(key); usleep(20000);
                }
            }
            else if (*step == 'K' || *step == 'V') {
                NSUInteger looks = 0;
                BOOL is = NO;
                while (!is && now() - from < 3000) {
                    if (looks++) usleep(5000);
                    is = *step == 'K' ? [ask(field, @"AXFocused") boolValue] : [ask(field, @"AXValue") isEqual:put];
                }
                [line appendFormat:@" (%s%@ after %.0f ms)", *step == 'K' ? "has the keys: " : "holds it: ", is ? @"yes" : @"no", now() - from];
            }
            else if (*step == 'k') [line appendFormat:@" (keys: %@%@ in %.1f ms)", [ask(field, @"AXFocused") boolValue] ? @"yes" : @"no", [ask(app, @"AXFocusedUIElement") isEqual:field] ? @" and the app says so" : @", and the app names another", now() - from];
            else if (*step == 'r') [line appendFormat:@" (%@)", text(ask(field, @"AXValue"))];
            if (strchr("wrkKVt", *step) == NULL) [line appendFormat:@" %c=%d in %.1f ms,", *step, error, now() - from];
        }
        NSString *first = text(ask(field, @"AXValue"));
        usleep(300000);
        id after = ask(app, @"AXFocusedUIElement");
        [line appendFormat:@" then %@, later %@, keys at %@ (%@)", first, text(ask(field, @"AXValue")), who(after), marked(after)];
        say(line);
        for (id each in ask(app, @"AXWindows")) if ([ask(each, @"AXFocused") boolValue]) say([NSString stringWithFormat:@"    the app's window with the keys is %@; the front app is %@", text(ask(each, @"AXTitle")), NSWorkspace.sharedWorkspace.frontmostApplication.localizedName]);
    }
    return 0;
}
