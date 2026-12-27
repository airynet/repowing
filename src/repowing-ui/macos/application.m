#import <AppKit/AppKit.h>
#import <objc/runtime.h>

// GPUI exposes applicationWillTerminate, by which time unsaved edits can no
// longer veto Quit. Route Dock and system requests through the same command
// as Command-Q. Do not enter GPUI synchronously from AppKit's delegate.
static void (*requestQuit)(void);
static BOOL mayTerminate = NO;

static NSApplicationTerminateReply shouldTerminate(id self, SEL cmd, NSApplication *app) {
    (void)self; (void)cmd; (void)app;
    if (mayTerminate) return NSTerminateNow;
    requestQuit();
    return NSTerminateCancel;
}

bool repowing_install_quit_handler(void (*request)(void)) {
    requestQuit = request;
    Class delegate = [NSApp.delegate class];
    return delegate && class_addMethod(delegate, @selector(applicationShouldTerminate:),
        (IMP)shouldTerminate, "Q@:@");
}

void repowing_allow_quit(void) {
    mayTerminate = YES;
}
