#import <Foundation/Foundation.h>
#import <CFNetwork/CFNetwork.h>

// The callback runs on the calling Git worker's run loop. Keep its source
// scoped to that loop and bound PAC lookup time even when the server is down.
static void resolved(void *context, CFArrayRef proxies, CFErrorRef error) {
    if (proxies && !error) *(CFArrayRef *)context = CFRetain(proxies);
}

static NSArray *evaluatePAC(NSDictionary *proxy, NSURL *target) {
    CFArrayRef result = NULL;
    CFStreamClientContext context = {0, &result, NULL, NULL, NULL};
    NSURL *url = proxy[(__bridge NSString *)kCFProxyAutoConfigurationURLKey];
    NSString *script = proxy[(__bridge NSString *)kCFProxyAutoConfigurationJavaScriptKey];
    CFRunLoopSourceRef source = NULL;
    if (url) {
        source = CFNetworkExecuteProxyAutoConfigurationURL((__bridge CFURLRef)url,
            (__bridge CFURLRef)target, resolved, &context);
    } else if (script) {
        source = CFNetworkExecuteProxyAutoConfigurationScript((__bridge CFStringRef)script,
            (__bridge CFURLRef)target, resolved, &context);
    }
    if (!source) return nil;
    CFStringRef mode = CFSTR("app.repowing.desktop.proxy");
    CFRunLoopAddSource(CFRunLoopGetCurrent(), source, mode);
    CFRunLoopRunInMode(mode, 3.0, true);
    CFRunLoopSourceInvalidate(source);
    CFRelease(source);
    return CFBridgingRelease(result);
}

// Accept the first explicit routing decision, including DIRECT. For HTTPS
// CFNetwork returns an HTTP CONNECT proxy, not an HTTPS transport to the proxy.
static NSString *endpoint(NSArray *proxies, NSURL *target) {
    for (NSDictionary *proxy in proxies) {
        NSString *type = proxy[(__bridge NSString *)kCFProxyTypeKey];
        if ([type isEqual:(__bridge NSString *)kCFProxyTypeNone]) return @"";
        if (target && ([type isEqual:(__bridge NSString *)kCFProxyTypeAutoConfigurationURL] ||
                       [type isEqual:(__bridge NSString *)kCFProxyTypeAutoConfigurationJavaScript])) {
            NSString *value = endpoint(evaluatePAC(proxy, target), nil);
            if (value) return value;
            continue;
        }
        BOOL socks = [type isEqual:(__bridge NSString *)kCFProxyTypeSOCKS];
        if (!socks && ![type isEqual:(__bridge NSString *)kCFProxyTypeHTTP] &&
            ![type isEqual:(__bridge NSString *)kCFProxyTypeHTTPS]) continue;
        NSString *host = proxy[(__bridge NSString *)kCFProxyHostNameKey];
        NSInteger port = [proxy[(__bridge NSString *)kCFProxyPortNumberKey] integerValue];
        if (!host.length || port < 1 || port > 65535) continue;
        if ([host containsString:@":"] && ![host hasPrefix:@"["])
            host = [NSString stringWithFormat:@"[%@]", host];
        return [NSString stringWithFormat:@"%@://%@:%ld", socks ? @"socks5h" : @"http", host, (long)port];
    }
    return nil;
}

bool repowing_system_proxy(const char *remote, char *output, size_t size) {
    @autoreleasepool {
        NSURL *url = [NSURL URLWithString:[NSString stringWithUTF8String:remote]];
        NSDictionary *settings = CFBridgingRelease(CFNetworkCopySystemProxySettings());
        if (!url || !settings) return false;
        NSArray *list = CFBridgingRelease(CFNetworkCopyProxiesForURL(
            (__bridge CFURLRef)url, (__bridge CFDictionaryRef)settings));
        NSString *value = endpoint(list, url);
        return value.length && [value getCString:output maxLength:size encoding:NSUTF8StringEncoding];
    }
}
