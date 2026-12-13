#import <AppKit/AppKit.h>
#include <stdint.h>
#include <unistd.h>

static NSWindow *ownedWindow(void *token) {
    if (![NSThread isMainThread]) return nil;
    for (NSWindow *window in NSApp.windows) {
        if ((__bridge void *)window == token) return window;
    }
    return nil;
}

void *lumit_editor_open(const char *title) {
    @autoreleasepool {
        if (![NSThread isMainThread]) return NULL;
        if (!NSApp) {
            NSApplication *app = [NSApplication sharedApplication];
            [app setActivationPolicy:NSApplicationActivationPolicyAccessory];
            [app finishLaunching];
        }
        NSWindowStyleMask style = NSWindowStyleMaskTitled | NSWindowStyleMaskClosable |
                                  NSWindowStyleMaskMiniaturizable;
        NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 640, 480)
                                                      styleMask:style
                                                        backing:NSBackingStoreBuffered
                                                          defer:NO];
        window.releasedWhenClosed = NO;
        window.title = [NSString stringWithUTF8String:title] ?: @"";
        [window center];
        return (__bridge_retained void *)window;
    }
}

void *lumit_editor_content(void *handle) {
    @autoreleasepool {
        NSWindow *window = (__bridge NSWindow *)handle;
        return (__bridge void *)window.contentView;
    }
}

int lumit_editor_resize(void *handle, int width, int height) {
    @autoreleasepool {
        NSWindow *window = ownedWindow(handle);
        if (!window || width < 1 || height < 1 || width > 32768 || height > 32768) return 0;
        NSRect frame = [window frameRectForContentRect:NSMakeRect(0, 0, width, height)];
        frame.origin = NSMakePoint(NSMinX(window.frame), NSMaxY(window.frame) - NSHeight(frame));
        [window setFrame:[window constrainFrameRect:frame toScreen:window.screen] display:YES];
        return 1;
    }
}

void lumit_editor_place(void *handle, int x, int y) {
    @autoreleasepool {
        NSWindow *window = (__bridge NSWindow *)handle;
        NSRect frame = window.frame;
        frame.origin = NSMakePoint(x, y - NSHeight(frame));
        for (NSScreen *screen in NSScreen.screens) {
            if (NSPointInRect(NSMakePoint(x, y - 1), screen.visibleFrame)) {
                [window setFrame:[window constrainFrameRect:frame toScreen:screen] display:NO];
                return;
            }
        }
        [window center];
    }
}

void lumit_editor_origin(void *handle, int *xy) {
    @autoreleasepool {
        NSWindow *window = (__bridge NSWindow *)handle;
        xy[0] = (int)NSMinX(window.frame);
        xy[1] = (int)NSMaxY(window.frame);
    }
}

void lumit_editor_front(void *handle) {
    @autoreleasepool {
        NSWindow *window = (__bridge NSWindow *)handle;
        [window makeKeyAndOrderFront:nil];
    }
}

int lumit_editor_visible(void *handle) {
    @autoreleasepool {
        NSWindow *window = (__bridge NSWindow *)handle;
        return window.visible || window.miniaturized;
    }
}

void lumit_editor_stack(void *handle) {
    @autoreleasepool {
        NSWindow *window = (__bridge NSWindow *)handle;
        pid_t front = NSWorkspace.sharedWorkspace.frontmostApplication.processIdentifier;
        NSWindowLevel level = front == getppid() || front == getpid() ?
                              NSFloatingWindowLevel : NSNormalWindowLevel;
        if (window.level != level) window.level = level;
    }
}

void lumit_editor_close(void *handle) {
    @autoreleasepool {
        NSWindow *window = (__bridge_transfer NSWindow *)handle;
        [window close];
    }
}

int lumit_editor_dispatch(void) {
    @autoreleasepool {
        if (!NSApp) return 0;
        NSEvent *event = [NSApp nextEventMatchingMask:NSEventMaskAny
                                            untilDate:[NSDate distantPast]
                                               inMode:NSDefaultRunLoopMode
                                              dequeue:YES];
        if (event) [NSApp sendEvent:event];
        [NSApp updateWindows];
        return event != nil;
    }
}

CFBundleRef lumit_vst_bundle(const UInt8 *bytes, CFIndex size) {
    @autoreleasepool {
        CFURLRef url = CFURLCreateFromFileSystemRepresentation(NULL, bytes, size, true);
        if (!url) return NULL;
        CFBundleRef bundle = CFBundleCreate(NULL, url);
        CFRelease(url);
        if (bundle && !CFBundleLoadExecutable(bundle)) {
            CFRelease(bundle);
            return NULL;
        }
        return bundle;
    }
}

void lumit_vst_release(CFBundleRef bundle) {
    @autoreleasepool {
        CFBundleUnloadExecutable(bundle);
        CFRelease(bundle);
    }
}
