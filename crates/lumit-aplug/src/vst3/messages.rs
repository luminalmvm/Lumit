use std::collections::BTreeMap;
use std::ffi::{c_void, CStr, CString};
use std::sync::Mutex;
use vst3::Steinberg::Vst::{
    IAttributeList, IAttributeListTrait, IConnectionPoint, IConnectionPointTrait, IMessage,
    IMessageTrait, TChar,
};
use vst3::Steinberg::{
    kInvalidArgument, kNotImplemented, kResultFalse, kResultOk, FIDString, FUnknown, TUID,
};
use vst3::{Class, ComPtr, ComWrapper};

const MAX_PROPERTY_BYTES: usize = 8 * 1024 * 1024;
const MAX_TEXT: usize = 65536;

enum Value {
    Int(i64),
    Float(f64),
    Text(Vec<TChar>),
    Binary(Vec<u8>),
}

#[derive(Default)]
struct Attributes(Mutex<BTreeMap<Vec<u8>, Value>>);

impl Class for Attributes {
    type Interfaces = (IAttributeList,);
}

impl Attributes {
    fn write(&self, id: FIDString, value: Value) -> i32 {
        if id.is_null() {
            return kInvalidArgument;
        }
        let Ok(mut values) = self.0.lock() else {
            return kResultFalse;
        };
        values.insert(unsafe { CStr::from_ptr(id) }.to_bytes().to_vec(), value);
        kResultOk
    }

    fn read(&self, id: FIDString, read: impl FnOnce(&Value) -> i32) -> i32 {
        if id.is_null() {
            return kInvalidArgument;
        }
        let Ok(values) = self.0.lock() else {
            return kResultFalse;
        };
        values
            .get(unsafe { CStr::from_ptr(id) }.to_bytes())
            .map_or(kResultFalse, read)
    }
}

impl IAttributeListTrait for Attributes {
    unsafe fn setInt(&self, id: FIDString, value: i64) -> i32 {
        self.write(id, Value::Int(value))
    }

    unsafe fn getInt(&self, id: FIDString, out: *mut i64) -> i32 {
        self.read(id, |value| {
            let (Value::Int(value), Some(out)) = (value, unsafe { out.as_mut() }) else {
                return kResultFalse;
            };
            *out = *value;
            kResultOk
        })
    }

    unsafe fn setFloat(&self, id: FIDString, value: f64) -> i32 {
        self.write(id, Value::Float(value))
    }

    unsafe fn getFloat(&self, id: FIDString, out: *mut f64) -> i32 {
        self.read(id, |value| {
            let (Value::Float(value), Some(out)) = (value, unsafe { out.as_mut() }) else {
                return kResultFalse;
            };
            *out = *value;
            kResultOk
        })
    }

    unsafe fn setString(&self, id: FIDString, value: *const TChar) -> i32 {
        if value.is_null() {
            return kInvalidArgument;
        }
        let mut text = Vec::new();
        for i in 0..MAX_TEXT {
            let ch = unsafe { value.add(i).read() };
            text.push(ch);
            if ch == 0 {
                return self.write(id, Value::Text(text));
            }
        }
        kInvalidArgument
    }

    unsafe fn getString(&self, id: FIDString, out: *mut TChar, size_in_bytes: u32) -> i32 {
        self.read(id, |value| {
            let Value::Text(text) = value else {
                return kResultFalse;
            };
            let room = size_in_bytes as usize / std::mem::size_of::<TChar>();
            if out.is_null() || room == 0 {
                return kInvalidArgument;
            }
            let length = text.len().saturating_sub(1).min(room - 1);
            unsafe {
                std::ptr::copy_nonoverlapping(text.as_ptr(), out, length);
                *out.add(length) = 0;
            }
            kResultOk
        })
    }

    unsafe fn setBinary(&self, id: FIDString, data: *const c_void, len: u32) -> i32 {
        if len as usize > MAX_PROPERTY_BYTES || (data.is_null() && len != 0) {
            return kInvalidArgument;
        }
        let bytes = if len == 0 {
            Vec::new()
        } else {
            unsafe { std::slice::from_raw_parts(data.cast::<u8>(), len as usize) }.to_vec()
        };
        self.write(id, Value::Binary(bytes))
    }

    unsafe fn getBinary(&self, id: FIDString, data: *mut *const c_void, len: *mut u32) -> i32 {
        self.read(id, |value| {
            let (Value::Binary(bytes), Some(data), Some(len)) =
                (value, unsafe { data.as_mut() }, unsafe { len.as_mut() })
            else {
                return kResultFalse;
            };
            *data = bytes.as_ptr().cast();
            *len = bytes.len() as u32;
            kResultOk
        })
    }
}

struct Message {
    name: Mutex<Option<CString>>,
    attrs: ComPtr<IAttributeList>,
}

impl Class for Message {
    type Interfaces = (IMessage,);
}

impl IMessageTrait for Message {
    unsafe fn getMessageID(&self) -> FIDString {
        self.name
            .lock()
            .ok()
            .and_then(|name| name.as_ref().map(|name| name.as_ptr()))
            .unwrap_or(std::ptr::null())
    }

    unsafe fn setMessageID(&self, id: FIDString) {
        if let Ok(mut name) = self.name.lock() {
            *name = unsafe { id.as_ref() }.map(|_| unsafe { CStr::from_ptr(id) }.to_owned());
        }
    }

    unsafe fn getAttributes(&self) -> *mut IAttributeList {
        self.attrs.as_ptr()
    }
}

pub(super) fn create(cid: &TUID, iid: &TUID, result: &mut *mut c_void) -> i32 {
    *result = std::ptr::null_mut();
    let made = if *cid == vst3::Steinberg::Vst::IMessage_iid {
        ComWrapper::new(Attributes::default())
            .to_com_ptr::<IAttributeList>()
            .and_then(|attrs| {
                ComWrapper::new(Message {
                    name: Mutex::new(None),
                    attrs,
                })
                .to_com_ptr::<FUnknown>()
            })
    } else if *cid == vst3::Steinberg::Vst::IAttributeList_iid {
        ComWrapper::new(Attributes::default()).to_com_ptr::<FUnknown>()
    } else {
        return kNotImplemented;
    };
    let Some(made) = made else {
        return kResultFalse;
    };
    let pointer = made.as_ptr();
    // SAFETY: the object was just built, and `queryInterface` is its own.
    unsafe { ((*(*pointer).vtbl).queryInterface)(pointer, iid, result) }
}

pub(super) struct Connections {
    component: ComPtr<IConnectionPoint>,
    controller: ComPtr<IConnectionPoint>,
    connected: (bool, bool),
}

impl Connections {
    pub fn open(
        component: &ComPtr<vst3::Steinberg::Vst::IComponent>,
        controller: &ComPtr<vst3::Steinberg::Vst::IEditController>,
    ) -> Option<Self> {
        let component = component.cast::<IConnectionPoint>()?;
        let controller = controller.cast::<IConnectionPoint>()?;
        let connected = unsafe {
            (
                component.connect(controller.as_ptr()) == kResultOk,
                controller.connect(component.as_ptr()) == kResultOk,
            )
        };
        Some(Self {
            component,
            controller,
            connected,
        })
    }
}

impl Drop for Connections {
    fn drop(&mut self) {
        unsafe {
            if self.connected.1 {
                self.controller.disconnect(self.component.as_ptr());
            }
            if self.connected.0 {
                self.component.disconnect(self.controller.as_ptr());
            }
        }
    }
}
