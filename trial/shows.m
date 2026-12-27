// An app that writes down its parent and its variables, and ends. It never merges.
#import <AppKit/AppKit.h>
extern char **environ;
int main(void) {
    @autoreleasepool {
        [NSApplication.sharedApplication finishLaunching];
        NSMutableString *says = [NSMutableString stringWithFormat:@"its parent is %d\n", getppid()];
        for (char **one = environ; *one; one++) [says appendFormat:@"%s\n", *one];
        [says writeToFile:[NSBundle.mainBundle.bundlePath stringByAppendingString:@".says"] atomically:YES encoding:NSUTF8StringEncoding error:nil];
    }
    return 0;
}
