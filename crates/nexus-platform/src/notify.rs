//! Short notes from the system itself, which show while the window of NEXUS is closed too.

#[cfg(target_os = "macos")]
mod live {
    use block2::RcBlock;
    use objc2::{
        define_class, msg_send,
        rc::Retained,
        runtime::{Bool, ProtocolObject},
        AnyThread, DefinedClass,
    };
    use objc2_foundation::{NSBundle, NSError, NSObject, NSObjectProtocol, NSString};
    use objc2_user_notifications::{
        UNAuthorizationOptions, UNMutableNotificationContent, UNNotificationRequest,
        UNNotificationResponse, UNUserNotificationCenter, UNUserNotificationCenterDelegate,
    };

    define_class!(
        // SAFETY: NSObject asks nothing of its subclasses, and this one has no Drop.
        #[unsafe(super(NSObject))]
        #[name = "NexusNoteClicked"]
        #[ivars = Box<dyn Fn() + Send + Sync>]
        struct Clicked;

        unsafe impl NSObjectProtocol for Clicked {}

        unsafe impl UNUserNotificationCenterDelegate for Clicked {
            #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
            fn clicked(
                &self,
                _: &UNUserNotificationCenter,
                _: &UNNotificationResponse,
                done: &block2::DynBlock<dyn Fn()>,
            ) {
                (self.ivars())();
                done.call(());
            }
        }
    );

    /// macOS ends a program that asks for this without being an app.
    fn center() -> Option<Retained<UNUserNotificationCenter>> {
        NSBundle::mainBundle().bundleIdentifier()?;
        Some(UNUserNotificationCenter::currentNotificationCenter())
    }

    pub fn start(clicked: impl Fn() + Send + Sync + 'static) {
        let Some(center) = center() else { return };
        let this = Clicked::alloc().set_ivars(Box::new(clicked));
        // SAFETY: the superclass is NSObject, whose `init` takes nothing.
        let this: Retained<Clicked> = unsafe { msg_send![super(this), init] };
        center.setDelegate(Some(ProtocolObject::from_ref(&*this)));
        // The system keeps no hold of it, and it is needed until the end.
        std::mem::forget(this);
    }

    pub fn say(title: &str, text: &str) {
        let Some(center) = center() else { return };
        let (title, text) = (title.to_owned(), text.to_owned());
        // Asks the user the first time, and later only tells what they said.
        let allowed = RcBlock::new(move |yes: Bool, _: *mut NSError| {
            if !yes.as_bool() {
                return;
            }
            let content = UNMutableNotificationContent::new();
            content.setTitle(&NSString::from_str(&title));
            content.setBody(&NSString::from_str(&text));
            // One with the same name takes the place of the one before.
            let name = NSString::from_str(&title);
            let request =
                UNNotificationRequest::requestWithIdentifier_content_trigger(&name, &content, None);
            UNUserNotificationCenter::currentNotificationCenter()
                .addNotificationRequest_withCompletionHandler(&request, None);
        });
        center.requestAuthorizationWithOptions_completionHandler(
            UNAuthorizationOptions::Alert,
            &allowed,
        );
    }
}

#[cfg(windows)]
mod live {
    use std::sync::{Arc, OnceLock};
    use windows::{
        core::{IInspectable, Result, HSTRING},
        Data::Xml::Dom::XmlDocument,
        Foundation::TypedEventHandler,
        UI::Notifications::{ToastNotification, ToastNotificationManager},
    };

    /// The installer gives this name to the entry in the Start menu, which Windows asks for.
    const NAME: &str = "org.nexus.desktop";
    static CLICKED: OnceLock<Arc<dyn Fn() + Send + Sync>> = OnceLock::new();

    pub fn start(clicked: impl Fn() + Send + Sync + 'static) {
        let _ = CLICKED.set(Arc::new(clicked));
    }

    pub fn say(title: &str, text: &str) {
        let (title, text) = (super::plain(title), super::plain(text));
        // It may take a moment, and this thread may belong to the window.
        std::thread::spawn(move || {
            if let Err(error) = show(&title, &text) {
                eprintln!("no notification: {error}");
            }
        });
    }

    fn show(title: &str, text: &str) -> Result<()> {
        let page = format!(
            "<toast><visual><binding template=\"ToastGeneric\"><text>{title}</text><text>{text}</text></binding></visual><audio silent=\"true\"/></toast>"
        );
        let document = XmlDocument::new()?;
        document.LoadXml(&HSTRING::from(page))?;
        let toast = ToastNotification::CreateToastNotification(&document)?;
        toast.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(
            |_, _| {
                if let Some(clicked) = CLICKED.get() {
                    clicked();
                }
                Ok(())
            },
        ))?;
        let name = HSTRING::from(NAME);
        ToastNotificationManager::CreateToastNotifierWithId(&name)?.Show(&toast)
    }
}

/// For XML. Without what it does not allow at all.
#[cfg(any(windows, test))]
fn plain(text: &str) -> String {
    let text: String = text.chars().filter(|c| !c.is_control()).collect();
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Runs `clicked` whenever someone clicks a note, from any thread. Call it once, at the start.
pub fn start(clicked: impl Fn() + Send + Sync + 'static) {
    live::start(clicked);
}

/// Shows a note, unless the user turned them off for NEXUS in the system. macOS asks them the first
/// time.
pub fn say(title: &str, text: &str) {
    live::say(title, text);
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_name_cannot_add_to_the_note() {
        let name = "<b>Tom & Ann</b>\u{7}\n";
        assert_eq!(super::plain(name), "&lt;b&gt;Tom &amp; Ann&lt;/b&gt;");
    }
}
