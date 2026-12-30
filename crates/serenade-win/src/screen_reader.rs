use windows::{
    Win32::{
        Foundation::{LPARAM, WPARAM},
        System::{
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree},
            Ole::SafeArrayDestroy,
            Variant::VARIANT,
        },
        UI::{
            Accessibility::{
                CUIAutomation, IUIAutomation, IUIAutomationCacheRequest, IUIAutomationCondition,
                IUIAutomationElement, IUIAutomationInvokePattern,
                IUIAutomationSelectionItemPattern, IUIAutomationTogglePattern, TreeScope,
                TreeScope_Children, TreeScope_Descendants, UIA_BoundingRectanglePropertyId,
                UIA_ControlTypePropertyId, UIA_E_ELEMENTNOTAVAILABLE,
                UIA_HasKeyboardFocusPropertyId, UIA_InvokePatternId, UIA_IsEnabledPropertyId,
                UIA_IsExpandCollapsePatternAvailablePropertyId,
                UIA_IsInvokePatternAvailablePropertyId, UIA_IsKeyboardFocusablePropertyId,
                UIA_IsOffscreenPropertyId, UIA_IsRangeValuePatternAvailablePropertyId,
                UIA_IsSelectionItemPatternAvailablePropertyId,
                UIA_IsTogglePatternAvailablePropertyId, UIA_IsValuePatternAvailablePropertyId,
                UIA_NamePropertyId, UIA_PROPERTY_ID, UIA_ProcessIdPropertyId,
                UIA_SelectionItemPatternId, UIA_TogglePatternId,
            },
            WindowsAndMessaging::{SendMessageW, WA_ACTIVE, WM_ACTIVATE},
        },
    },
    core::{Error, Result},
};

use crate::use_com_on_this_thread;

const FIRST_KIND: i32 = 50_000;
const KINDS: [&str; 39] = [
    "button",
    "calendar",
    "check box",
    "combo box",
    "edit",
    "link",
    "image",
    "list item",
    "list",
    "menu",
    "menu bar",
    "menu item",
    "progress bar",
    "radio button",
    "scroll bar",
    "slider",
    "spinner",
    "status bar",
    "tab",
    "tab item",
    "text",
    "tool bar",
    "tool tip",
    "tree",
    "tree item",
    "custom",
    "group",
    "thumb",
    "data grid",
    "data item",
    "document",
    "split button",
    "window",
    "pane",
    "header",
    "header item",
    "table",
    "title bar",
    "separator",
];
const WAYS_TO_USE: [UIA_PROPERTY_ID; 6] = [
    UIA_IsInvokePatternAvailablePropertyId,
    UIA_IsTogglePatternAvailablePropertyId,
    UIA_IsSelectionItemPatternAvailablePropertyId,
    UIA_IsExpandCollapsePatternAvailablePropertyId,
    UIA_IsRangeValuePatternAvailablePropertyId,
    UIA_IsValuePatternAvailablePropertyId,
];

/// Sees the windows of another process the way a screen reader does.
pub struct ScreenReader {
    automation: IUIAutomation,
    wanted: IUIAutomationCacheRequest,
}

/// Something in a window that a screen reader can tell about.
#[derive(Clone, Debug)]
pub struct Told {
    element: IUIAutomationElement,
    pub id: Vec<i32>,
    pub process: u32,
    pub kind: &'static str,
    pub name: String,
    pub is_enabled: bool,
    pub is_on_screen: bool,
    pub takes_keys: bool,
    pub has_keys: bool,
    pub can_be_used: bool,
    pub place: [i32; 4],
}

impl ScreenReader {
    pub fn new() -> Result<Self> {
        use_com_on_this_thread()?;
        unsafe {
            let automation: IUIAutomation =
                CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
            let wanted = automation.CreateCacheRequest()?;
            let properties = [
                UIA_NamePropertyId,
                UIA_ProcessIdPropertyId,
                UIA_ControlTypePropertyId,
                UIA_IsEnabledPropertyId,
                UIA_IsOffscreenPropertyId,
                UIA_IsKeyboardFocusablePropertyId,
                UIA_HasKeyboardFocusPropertyId,
                UIA_BoundingRectanglePropertyId,
            ];
            for property in properties.into_iter().chain(WAYS_TO_USE) {
                wanted.AddProperty(property)?;
            }
            Ok(Self { automation, wanted })
        }
    }

    pub fn windows_of(&self, process: u32) -> Result<Vec<Told>> {
        let process = VARIANT::from(process.cast_signed());
        let is_wanted = unsafe {
            self.automation
                .CreatePropertyCondition(UIA_ProcessIdPropertyId, &process)?
        };
        self.windows(&is_wanted)
    }

    pub fn all_windows(&self) -> Result<Vec<Told>> {
        self.windows(&unsafe { self.automation.CreateTrueCondition()? })
    }

    fn windows(&self, is_wanted: &IUIAutomationCondition) -> Result<Vec<Told>> {
        let found = unsafe {
            let desktop = self.automation.GetRootElement()?;
            desktop.FindAllBuildCache(TreeScope_Children, is_wanted, &self.wanted)?
        };
        (0..unsafe { found.Length()? })
            .filter_map(|number| self.still_there(unsafe { found.GetElement(number) }))
            .collect()
    }

    pub fn everything_in(&self, window: &Told) -> Result<Vec<Told>> {
        let inside = unsafe {
            let is_told = self.automation.ControlViewCondition()?;
            let depth: TreeScope = TreeScope_Descendants;
            window
                .element
                .FindAllBuildCache(depth, &is_told, &self.wanted)?
        };
        (0..unsafe { inside.Length()? })
            .filter_map(|number| self.still_there(unsafe { inside.GetElement(number) }))
            .collect()
    }

    /// A window may take something away while it is being read.
    fn still_there(&self, element: Result<IUIAutomationElement>) -> Option<Result<Told>> {
        let told = element.and_then(|element| self.told(element));
        let is_gone = |error: &Error| error.code().0.cast_unsigned() == UIA_E_ELEMENTNOTAVAILABLE;
        (!told.as_ref().is_err_and(is_gone)).then_some(told)
    }

    fn told(&self, element: IUIAutomationElement) -> Result<Told> {
        let is = |property| unsafe {
            let value = element.GetCachedPropertyValue(property);
            value.and_then(|value| bool::try_from(&value))
        };
        let place = unsafe { element.CachedBoundingRectangle()? };
        let kind = unsafe { element.CachedControlType()?.0 } - FIRST_KIND;
        let kind = usize::try_from(kind).ok().and_then(|kind| KINDS.get(kind));
        Ok(Told {
            id: self.id_of(&element)?,
            process: unsafe { element.CachedProcessId()? }.cast_unsigned(),
            kind: kind.copied().unwrap_or("unknown"),
            name: unsafe { element.CachedName()? }.to_string(),
            is_enabled: unsafe { element.CachedIsEnabled()? }.as_bool(),
            is_on_screen: !unsafe { element.CachedIsOffscreen()? }.as_bool(),
            takes_keys: unsafe { element.CachedIsKeyboardFocusable()? }.as_bool(),
            has_keys: unsafe { element.CachedHasKeyboardFocus()? }.as_bool(),
            can_be_used: WAYS_TO_USE.into_iter().any(|way| is(way).unwrap_or(false)),
            place: [place.left, place.top, place.right, place.bottom],
            element,
        })
    }

    fn id_of(&self, element: &IUIAutomationElement) -> Result<Vec<i32>> {
        unsafe {
            let list = element.GetRuntimeId()?;
            let mut numbers = std::ptr::null_mut();
            let copied = self
                .automation
                .IntSafeArrayToNativeArray(list, &raw mut numbers);
            let _ = SafeArrayDestroy(list);
            let count = copied?;
            let id = std::slice::from_raw_parts(numbers, count as usize).to_vec();
            CoTaskMemFree(Some(numbers.cast()));
            Ok(id)
        }
    }
}

impl Told {
    pub fn press(&self) -> Result<()> {
        let element = &self.element;
        unsafe {
            let press =
                element.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId);
            if let Ok(press) = press {
                return press.Invoke();
            }
            let turn =
                element.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId);
            if let Ok(turn) = turn {
                return turn.Toggle();
            }
            let choose: IUIAutomationSelectionItemPattern =
                element.GetCurrentPatternAs(UIA_SelectionItemPatternId)?;
            choose.Select()
        }
    }

    /// Lets a window believe that it is in front, without bringing it there.
    pub fn believe_in_front(&self) -> Result<()> {
        unsafe {
            let window = self.element.CurrentNativeWindowHandle()?;
            SendMessageW(
                window,
                WM_ACTIVATE,
                Some(WPARAM(WA_ACTIVE as usize)),
                Some(LPARAM(0)),
            );
        }
        Ok(())
    }
}
