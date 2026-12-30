use std::{fmt, io, path::Path, sync::mpsc};

use serenade_core::{Cookie, Token};
use webview2_com::{
    CoTaskMemPWSTR, ContainsFullScreenElementChangedEventHandler, CoreWebView2EnvironmentOptions,
    CreateCoreWebView2EnvironmentCompletedHandler, GetCookiesCompletedHandler,
    Microsoft::Web::WebView2::Win32::{
        CreateCoreWebView2EnvironmentWithOptions, ICoreWebView2_2, ICoreWebView2_8,
        ICoreWebView2Cookie, ICoreWebView2CookieList, ICoreWebView2Environment,
        ICoreWebView2EnvironmentOptions,
    },
    take_pwstr, wait_with_pump,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows_core::{BOOL, HRESULT, Interface, PCWSTR, PWSTR};
use wry::{WebView, WebViewExtWindows};

const FILE_NOT_FOUND: HRESULT = HRESULT(0x8007_0002_u32.cast_signed());

pub type StoredCookies = Vec<Cookie>;

#[derive(Debug)]
pub enum OpenError {
    MissingWebview,
    Windows(windows_core::Error),
    Webview(webview2_com::Error),
    Wry(wry::Error),
    Window(tao::error::OsError),
    NoHandle,
    Profile(io::Error),
}

impl fmt::Display for OpenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingWebview => f.write_str("the WebView2 runtime is missing"),
            Self::Windows(error) => error.fmt(f),
            Self::Webview(error) => write!(f, "{error:?}"),
            Self::Wry(error) => error.fmt(f),
            Self::Window(error) => error.fmt(f),
            Self::NoHandle => f.write_str("the window has no handle"),
            Self::Profile(error) => write!(f, "the browser profile could not be created: {error}"),
        }
    }
}

impl From<windows_core::Error> for OpenError {
    fn from(error: windows_core::Error) -> Self {
        match error.code() {
            FILE_NOT_FOUND => Self::MissingWebview,
            _ => Self::Windows(error),
        }
    }
}

pub fn create(
    profile: &Path,
    browser_arguments: &str,
) -> Result<ICoreWebView2Environment, OpenError> {
    let folder = CoTaskMemPWSTR::from(profile.to_string_lossy().as_ref());
    let options = CoreWebView2EnvironmentOptions::default();
    let (created, environment) = mpsc::channel();
    let handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
        move |outcome, environment| {
            let _ = created.send(outcome.map(|()| environment));
            Ok(())
        },
    ));
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        options.set_is_custom_crash_reporting_enabled(true);
        options.set_additional_browser_arguments(browser_arguments.to_owned());
        CreateCoreWebView2EnvironmentWithOptions(
            PCWSTR::null(),
            *folder.as_ref().as_pcwstr(),
            &ICoreWebView2EnvironmentOptions::from(options),
            &handler,
        )?;
    }
    wait_with_pump(environment)
        .map_err(OpenError::Webview)??
        .ok_or(OpenError::MissingWebview)
}

pub fn set_muted(webview: &WebView, is_muted: bool) -> windows_core::Result<()> {
    unsafe {
        webview
            .controller()
            .CoreWebView2()?
            .cast::<ICoreWebView2_8>()?
            .SetIsMuted(is_muted)
    }
}

pub fn on_full_screen(
    webview: &WebView,
    changed: impl Fn(bool) + 'static,
) -> windows_core::Result<()> {
    let handler = ContainsFullScreenElementChangedEventHandler::create(Box::new(move |page, _| {
        let Some(page) = page else {
            return Ok(());
        };
        let mut is_full = BOOL::default();
        unsafe { page.ContainsFullScreenElement(&mut is_full)? };
        changed(is_full.as_bool());
        Ok(())
    }));
    let mut registration = 0;
    unsafe {
        webview
            .controller()
            .CoreWebView2()?
            .add_ContainsFullScreenElementChanged(&handler, &mut registration)
    }
}

pub fn read_cookies(
    webview: &WebView,
    url: &str,
    done: impl FnOnce(StoredCookies) + 'static,
) -> windows_core::Result<()> {
    let url = CoTaskMemPWSTR::from(url);
    let handler = GetCookiesCompletedHandler::create(Box::new(move |outcome, list| {
        outcome?;
        done(list.map(collect).transpose()?.unwrap_or_default());
        Ok(())
    }));
    unsafe {
        webview
            .controller()
            .CoreWebView2()?
            .cast::<ICoreWebView2_2>()?
            .CookieManager()?
            .GetCookies(*url.as_ref().as_pcwstr(), &handler)
    }
}

pub fn wait_for_cookies(webview: &WebView, url: &str) -> Result<StoredCookies, OpenError> {
    let (done, cookies) = mpsc::channel();
    read_cookies(webview, url, move |cookies| {
        let _ = done.send(cookies);
    })?;
    wait_with_pump(cookies).map_err(OpenError::Webview)
}

/// `wry` cuts the leading dot off a cookie's domain, and YouTube's cookies need it.
pub fn set_cookies(webview: &WebView, cookies: &[Cookie]) -> windows_core::Result<()> {
    let manager = unsafe {
        let page = webview.controller().CoreWebView2()?;
        page.cast::<ICoreWebView2_2>()?.CookieManager()?
    };
    for cookie in cookies {
        let parts = [
            &cookie.name,
            cookie.value.expose(),
            &cookie.domain,
            &cookie.path,
        ];
        let [name, value, domain, path] = parts.map(CoTaskMemPWSTR::from);
        unsafe {
            let cookie = manager.CreateCookie(
                *name.as_ref().as_pcwstr(),
                *value.as_ref().as_pcwstr(),
                *domain.as_ref().as_pcwstr(),
                *path.as_ref().as_pcwstr(),
            )?;
            cookie.SetIsSecure(true)?;
            manager.AddOrUpdateCookie(&cookie)?;
        }
    }
    Ok(())
}

fn collect(list: ICoreWebView2CookieList) -> windows_core::Result<StoredCookies> {
    let mut count = 0;
    unsafe { list.Count(&mut count)? };
    (0..count)
        .map(|index| read(&unsafe { list.GetValueAtIndex(index)? }))
        .collect()
}

fn read(cookie: &ICoreWebView2Cookie) -> windows_core::Result<Cookie> {
    let text = |read: &dyn Fn(*mut PWSTR) -> windows_core::Result<()>| {
        let mut text = PWSTR::null();
        read(&mut text)?;
        windows_core::Result::Ok(take_pwstr(text))
    };
    Ok(Cookie {
        name: text(&|out| unsafe { cookie.Name(out) })?,
        value: Token::new(text(&|out| unsafe { cookie.Value(out) })?),
        domain: text(&|out| unsafe { cookie.Domain(out) })?,
        path: text(&|out| unsafe { cookie.Path(out) })?,
    })
}
