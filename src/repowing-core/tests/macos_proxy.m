#import "../src/network_proxy/macos.m"

// Exercise CFNetwork without modifying network preferences or using a PAC server.
int main(void) {
    @autoreleasepool {
        NSURL *url = [NSURL URLWithString:@"https://repo.example.invalid/team/repo.git"];
        NSString *type = (__bridge NSString *)kCFProxyTypeKey;
        NSString *host = (__bridge NSString *)kCFProxyHostNameKey;
        NSString *port = (__bridge NSString *)kCFProxyPortNumberKey;
        NSDictionary *proxy = @{type: (__bridge NSString *)kCFProxyTypeHTTPS,
                                 host: @"127.0.0.1", port: @19876};
        NSDictionary *direct = @{type: (__bridge NSString *)kCFProxyTypeNone};
        NSDictionary *socks = @{type: (__bridge NSString *)kCFProxyTypeSOCKS,
                                 host: @"::1", port: @1080};
        NSCAssert([endpoint(@[proxy], url) isEqual:@"http://127.0.0.1:19876"], @"CONNECT");
        NSCAssert([endpoint(@[socks], url) isEqual:@"socks5h://[::1]:1080"], @"IPv6");
        NSString *bypass = endpoint(@[direct, proxy], url);
        NSCAssert([bypass isEqual:@""], @"DIRECT must take precedence");
        NSDictionary *pac = @{
            type: (__bridge NSString *)kCFProxyTypeAutoConfigurationJavaScript,
            (__bridge NSString *)kCFProxyAutoConfigurationJavaScriptKey:
                @"function FindProxyForURL(url,host) { return host == 'repo.example.invalid'"
                 " ? 'PROXY 127.0.0.1:19876; DIRECT' : 'DIRECT'; }"
        };
        NSCAssert([endpoint(@[pac], url) isEqual:@"http://127.0.0.1:19876"], @"PAC");
        NSURL *other = [NSURL URLWithString:@"https://other.example.invalid/"];
        NSCAssert([endpoint(@[pac], other) isEqual:@""], @"PAC bypass");
    }
}
