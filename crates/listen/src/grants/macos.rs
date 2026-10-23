//! macOS: Accessibility through `AXIsProcessTrusted`, the Microphone
//! through AVFoundation. Checking never prompts; only `ask_microphone` and
//! `ask_accessibility` show macOS's prompts.

use super::{Granter, Grants, Microphone};
use block2::RcBlock;
use core_foundation::base::{Boolean, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::{CFDictionary, CFDictionaryRef};
use core_foundation::string::{CFString, CFStringRef};
use objc2::rc::autoreleasepool;
use objc2::runtime::Bool;
use objc2::{class, msg_send};
use objc2_foundation::NSString;

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> Boolean;
    fn AXIsProcessTrustedWithOptions(options: CFDictionaryRef) -> Boolean;
    static kAXTrustedCheckOptionPrompt: CFStringRef;
}

#[link(name = "AVFoundation", kind = "framework")]
unsafe extern "C" {
    static AVMediaTypeAudio: &'static NSString;
}

/// macOS's own grants, for this process.
pub struct System;

impl Granter for System {
    fn check(&self) -> Grants {
        // Its own pool: it runs on long-lived tokio threads, which have
        // none to take what AVFoundation autoreleases.
        autoreleasepool(|_| {
            // SAFETY: both only read this process's grants; the media type
            // is an immutable AVFoundation constant.
            let (accessibility, status) = unsafe {
                let status: isize = msg_send![
                    class!(AVCaptureDevice),
                    authorizationStatusForMediaType: AVMediaTypeAudio
                ];
                (AXIsProcessTrusted() != 0, status)
            };
            Grants {
                accessibility,
                microphone: microphone(status),
            }
        })
    }

    fn fresh_accessibility(&self) -> anyhow::Result<bool> {
        super::fresh()
    }

    fn ask_microphone(&self) {
        let answered = RcBlock::new(|granted: Bool| {
            let answer = if granted.as_bool() {
                "granted"
            } else {
                "denied"
            };
            tracing::info!("the Microphone {answer}");
        });
        // SAFETY: the media type is an immutable constant, and AVFoundation
        // keeps the handler until it has called it.
        unsafe {
            let _: () = msg_send![
                class!(AVCaptureDevice),
                requestAccessForMediaType: AVMediaTypeAudio,
                completionHandler: &*answered
            ];
        }
    }

    fn ask_accessibility(&self) {
        // SAFETY: the option key is an immutable constant and `options`
        // outlives the call.
        unsafe {
            let key = CFString::wrap_under_get_rule(kAXTrustedCheckOptionPrompt);
            let options = CFDictionary::from_CFType_pairs(&[(key, CFBoolean::true_value())]);
            AXIsProcessTrustedWithOptions(options.as_concrete_TypeRef());
        }
    }
}

/// An `AVAuthorizationStatus` as the Microphone's grant: 0 not asked, 1
/// restricted, 2 denied, 3 granted.
fn microphone(status: isize) -> Microphone {
    match status {
        0 => Microphone::NotAsked,
        1 => Microphone::Restricted,
        3 => Microphone::Granted,
        _ => Microphone::Denied,
    }
}
