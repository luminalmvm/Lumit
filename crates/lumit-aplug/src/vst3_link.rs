use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ffi::{c_void, CStr, CString};

use vst3::Steinberg::Vst::IAttributeList_::AttrID;
use vst3::Steinberg::Vst::{
    IAttributeList, IAttributeListTrait, IComponent, IConnectionPoint, IConnectionPointTrait,
    IEditController, IHostApplication, IHostApplicationTrait, IMessage, IMessageTrait, String128,
    TChar,
};
use vst3::Steinberg::{
    kInvalidArgument, kNoInterface, kResultFalse, kResultOk, tresult, FIDString, FUnknown, TUID,
};
use vst3::{Class, ComPtr, ComWrapper, Interface};

use crate::vst3::write_wide;

/// The wire between a plugin's two halves. Many plugins declare no parameters
/// until it is there.
pub(crate) struct Link {
    component: ComPtr<IConnectionPoint>,
    controller: ComPtr<IConnectionPoint>,
}

impl Link {
    pub(crate) fn between(
        component: &ComPtr<IComponent>,
        controller: &ComPtr<IEditController>,
    ) -> Option<Self> {
        let link = Self {
            component: component.cast()?,
            controller: controller.cast()?,
        };
        // SAFETY: the plugin's own functions, on two live halves, each given
        // the other, which `link` holds until they are parted.
        unsafe {
            link.component.connect(link.controller.as_ptr());
            link.controller.connect(link.component.as_ptr());
        }
        Some(link)
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        // SAFETY: the plugin's own functions, paired with the two in `between`.
        unsafe {
            self.component.disconnect(self.controller.as_ptr());
            self.controller.disconnect(self.component.as_ptr());
        }
    }
}

/// The host, as the plugin sees it: its name, and the messages one half sends
/// the other.
pub(crate) struct HostContext;

impl Class for HostContext {
    type Interfaces = (IHostApplication,);
}

impl IHostApplicationTrait for HostContext {
    unsafe fn getName(&self, name: *mut String128) -> tresult {
        if name.is_null() {
            return kInvalidArgument;
        }
        // SAFETY: the caller guarantees a writable `String128`.
        unsafe { write_wide(&mut *name, "Lumit") };
        kResultOk
    }

    unsafe fn createInstance(
        &self,
        cid: *mut TUID,
        iid: *mut TUID,
        obj: *mut *mut c_void,
    ) -> tresult {
        if cid.is_null() || iid.is_null() || obj.is_null() {
            return kInvalidArgument;
        }
        // SAFETY: the caller guarantees a class id of sixteen bytes.
        let asked = unsafe { *cid }.map(|byte| byte as u8);
        let made = if asked == IMessage::IID {
            ComWrapper::new(Message::default()).to_com_ptr::<FUnknown>()
        } else if asked == IAttributeList::IID {
            ComWrapper::new(Attributes::default()).to_com_ptr::<FUnknown>()
        } else {
            None
        };
        let Some(made) = made else {
            // SAFETY: the caller guarantees a writable pointer.
            unsafe { *obj = std::ptr::null_mut() };
            return kNoInterface;
        };
        let pointer = made.as_ptr();
        // SAFETY: the object was just built, and `queryInterface` is its own.
        unsafe { ((*(*pointer).vtbl).queryInterface)(pointer, iid, obj) }
    }
}

struct Message {
    id: RefCell<CString>,
    attributes: ComWrapper<Attributes>,
}

impl Default for Message {
    fn default() -> Self {
        Self {
            id: RefCell::default(),
            attributes: ComWrapper::new(Attributes::default()),
        }
    }
}

impl Class for Message {
    type Interfaces = (IMessage,);
}

impl IMessageTrait for Message {
    unsafe fn getMessageID(&self) -> FIDString {
        let id = self.id.try_borrow();
        id.map_or(std::ptr::null(), |id| id.as_ptr())
    }

    unsafe fn setMessageID(&self, id: FIDString) {
        if let (false, Ok(mut held)) = (id.is_null(), self.id.try_borrow_mut()) {
            // SAFETY: the caller guarantees a nul-terminated string.
            *held = unsafe { CStr::from_ptr(id) }.to_owned();
        }
    }

    unsafe fn getAttributes(&self) -> *mut IAttributeList {
        let list = self.attributes.as_com_ref::<IAttributeList>();
        list.map_or(std::ptr::null_mut(), |list| list.as_ptr())
    }
}

enum Attribute {
    Int(i64),
    Float(f64),
    Text(Vec<TChar>),
    Bytes(Vec<u8>),
}

#[derive(Default)]
struct Attributes(RefCell<BTreeMap<CString, Attribute>>);

impl Class for Attributes {
    type Interfaces = (IAttributeList,);
}

impl Attributes {
    /// # Safety
    ///
    /// `id` is null or a nul-terminated string.
    unsafe fn keep(&self, id: AttrID, value: Attribute) -> tresult {
        let (false, Ok(mut held)) = (id.is_null(), self.0.try_borrow_mut()) else {
            return kInvalidArgument;
        };
        // SAFETY: as this function asks.
        held.insert(unsafe { CStr::from_ptr(id) }.to_owned(), value);
        kResultOk
    }

    /// # Safety
    ///
    /// As [`Attributes::keep`].
    unsafe fn give(&self, id: AttrID, give: impl FnOnce(&Attribute) -> bool) -> tresult {
        let (false, Ok(held)) = (id.is_null(), self.0.try_borrow()) else {
            return kInvalidArgument;
        };
        // SAFETY: as this function asks.
        match held.get(unsafe { CStr::from_ptr(id) }) {
            Some(value) if give(value) => kResultOk,
            _ => kResultFalse,
        }
    }
}

// SAFETY, for every pointer below: the caller guarantees the ones it passes for
// reading or writing, at the sizes it says, as the SDK declares.
impl IAttributeListTrait for Attributes {
    unsafe fn setInt(&self, id: AttrID, value: i64) -> tresult {
        unsafe { self.keep(id, Attribute::Int(value)) }
    }

    unsafe fn getInt(&self, id: AttrID, value: *mut i64) -> tresult {
        let give = |held: &Attribute| match held {
            Attribute::Int(held) if !value.is_null() => {
                unsafe { *value = *held };
                true
            }
            _ => false,
        };
        unsafe { self.give(id, give) }
    }

    unsafe fn setFloat(&self, id: AttrID, value: f64) -> tresult {
        unsafe { self.keep(id, Attribute::Float(value)) }
    }

    unsafe fn getFloat(&self, id: AttrID, value: *mut f64) -> tresult {
        let give = |held: &Attribute| match held {
            Attribute::Float(held) if !value.is_null() => {
                unsafe { *value = *held };
                true
            }
            _ => false,
        };
        unsafe { self.give(id, give) }
    }

    unsafe fn setString(&self, id: AttrID, string: *const TChar) -> tresult {
        if string.is_null() {
            return kInvalidArgument;
        }
        let mut length = 0;
        while unsafe { *string.add(length) } != 0 {
            length += 1;
        }
        let text = unsafe { std::slice::from_raw_parts(string, length) }.to_vec();
        unsafe { self.keep(id, Attribute::Text(text)) }
    }

    unsafe fn getString(&self, id: AttrID, string: *mut TChar, size_in_bytes: u32) -> tresult {
        let room = size_in_bytes as usize / std::mem::size_of::<TChar>();
        let give = |held: &Attribute| match held {
            Attribute::Text(held) if !string.is_null() && room > 0 => {
                let length = held.len().min(room - 1);
                unsafe {
                    std::ptr::copy_nonoverlapping(held.as_ptr(), string, length);
                    *string.add(length) = 0;
                }
                true
            }
            _ => false,
        };
        unsafe { self.give(id, give) }
    }

    unsafe fn setBinary(&self, id: AttrID, data: *const c_void, size_in_bytes: u32) -> tresult {
        let bytes = match (data.is_null(), size_in_bytes as usize) {
            (_, 0) => Vec::new(),
            (true, _) => return kInvalidArgument,
            (false, size) => {
                unsafe { std::slice::from_raw_parts(data.cast::<u8>(), size) }.to_vec()
            }
        };
        unsafe { self.keep(id, Attribute::Bytes(bytes)) }
    }

    unsafe fn getBinary(
        &self,
        id: AttrID,
        data: *mut *const c_void,
        size_in_bytes: *mut u32,
    ) -> tresult {
        let give = |held: &Attribute| match held {
            Attribute::Bytes(held) if !data.is_null() && !size_in_bytes.is_null() => {
                unsafe {
                    *data = held.as_ptr().cast();
                    *size_in_bytes = u32::try_from(held.len()).unwrap_or(0);
                }
                true
            }
            _ => false,
        };
        unsafe { self.give(id, give) }
    }
}
