#import <AppKit/AppKit.h>
#import <PDFKit/PDFKit.h>
#include <dispatch/dispatch.h>

static PDFDocument *load_pdf_document(const char *utf8_path) {
    if (utf8_path == NULL) {
        return nil;
    }
    NSString *path = [NSString stringWithUTF8String:utf8_path];
    if (path == nil || path.length == 0) {
        return nil;
    }
    NSURL *url = [NSURL fileURLWithPath:path];
    if (url == nil) {
        return nil;
    }
    return [[PDFDocument alloc] initWithURL:url];
}

int newpdf_can_print_pdf(const char *utf8_path) {
    @autoreleasepool {
        PDFDocument *doc = load_pdf_document(utf8_path);
        return doc != nil ? 0 : 1;
    }
}

int newpdf_print_pdf(const char *utf8_path) {
    @autoreleasepool {
        PDFDocument *doc = load_pdf_document(utf8_path);
        if (doc == nil) {
            return 1;
        }

        dispatch_async(dispatch_get_main_queue(), ^{
            @autoreleasepool {
                NSPrintInfo *printInfo = [[NSPrintInfo sharedPrintInfo] copy];
                [printInfo setHorizontalPagination:NSPrintingPaginationModeFit];
                [printInfo setVerticalPagination:NSPrintingPaginationModeFit];
                [printInfo setHorizontallyCentered:YES];
                [printInfo setVerticallyCentered:YES];

                NSPrintOperation *op = [doc printOperationForPrintInfo:printInfo
                                                          scalingMode:kPDFPrintPageScaleDownToFit
                                                           autoRotate:YES];
                if (op == nil) {
                    return;
                }
                [op setShowsPrintPanel:YES];
                [op setShowsProgressPanel:YES];

                NSWindow *keyWindow = [NSApp keyWindow];
                if (keyWindow != nil) {
                    [op runOperationModalForWindow:keyWindow
                                          delegate:nil
                                    didRunSelector:NULL
                                       contextInfo:NULL];
                } else {
                    [op runOperation];
                }
            }
        });

        return 0;
    }
}

void newpdf_set_app_icon_png(const unsigned char *bytes, size_t len) {
    if (bytes == NULL || len == 0) {
        return;
    }
    @autoreleasepool {
        NSData *data = [NSData dataWithBytes:bytes length:len];
        NSImage *icon = [[NSImage alloc] initWithData:data];
        if (icon != nil) {
            [NSApp setApplicationIconImage:icon];
        }
    }
}
