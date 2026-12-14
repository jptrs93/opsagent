//! Plain values exchanged between WASM and the view components.
use js_sys::{Array, Date, Object, Reflect, Uint8Array};
use std::collections::BTreeMap;
use wasm_bindgen::prelude::*;

pub fn bad(message: &str) -> JsValue {
    js_sys::Error::new(message).into()
}
pub fn get(v: &JsValue, key: &str) -> JsValue {
    if v.is_undefined() || v.is_null() {
        return JsValue::UNDEFINED;
    }
    Reflect::get(v, &key.into()).unwrap_or(JsValue::UNDEFINED)
}
pub fn set(v: &JsValue, key: &str, child: JsValue) {
    if !child.is_undefined() {
        Reflect::set(v, &key.into(), &child).unwrap();
    }
}
pub fn pair(key: &str, value: JsValue) -> JsValue {
    let obj = Object::new();
    set(&obj, key, value);
    obj.into()
}
fn as_date(v: JsValue) -> JsValue {
    if v.is_undefined() {
        v
    } else {
        Date::new(&v).into()
    }
}
pub fn read<T: Model>(v: &JsValue) -> Result<T, JsValue> {
    T::read(v)
}
pub trait Model: Sized {
    fn read(v: &JsValue) -> Result<Self, JsValue>;
    fn js(&self) -> JsValue;
    const BYTE: bool = false;
}
macro_rules! number {
    ($($t:ty),*) => {$(impl Model for $t {
        const BYTE:bool = matches!(stringify!($t).as_bytes(),b"u8");
        fn read(v:&JsValue) -> Result<Self,JsValue> {
            if v.is_undefined() || v.is_null() {return Ok(0 as $t);}
            let n = if let Some(d)=v.dyn_ref::<Date>() { d.get_time() }
                else if let Some(n) = v.as_f64() { n }
                else {v.as_string().and_then(|s| s.parse().ok()).ok_or_else(||bad("Expected a number"))?};
            let value = n as $t;
            if !n.is_finite() || value as f64 != n { return Err(bad("Invalid numeric field")); }
            Ok(value)
        }
        fn js(&self) -> JsValue { JsValue::from_f64(*self as f64) }
    })*};
}
number!(u8, u16, u32, u64, i32, i64, f64);
impl Model for String {
    fn read(v: &JsValue) -> Result<Self, JsValue> {
        if v.is_undefined() || v.is_null() {
            Ok(String::new())
        } else {
            v.as_string().ok_or_else(|| bad("Expected text"))
        }
    }
    fn js(&self) -> JsValue {
        self.as_str().into()
    }
}
impl Model for bool {
    fn read(v: &JsValue) -> Result<Self, JsValue> {
        if v.is_undefined() || v.is_null() {
            Ok(false)
        } else {
            v.as_bool().ok_or_else(|| bad("Expected a boolean"))
        }
    }
    fn js(&self) -> JsValue {
        (*self).into()
    }
}
impl<T: Model> Model for Option<T> {
    fn read(v: &JsValue) -> Result<Self, JsValue> {
        if v.is_null() || v.is_undefined() {
            Ok(None)
        } else {
            T::read(v).map(Some)
        }
    }
    fn js(&self) -> JsValue {
        self.as_ref().map(Model::js).unwrap_or(JsValue::UNDEFINED)
    }
}
impl<T: Model> Model for Box<T> {
    fn read(v: &JsValue) -> Result<Self, JsValue> {
        T::read(v).map(Box::new)
    }
    fn js(&self) -> JsValue {
        self.as_ref().js()
    }
}
impl<T: Model> Model for Vec<T> {
    fn read(v: &JsValue) -> Result<Self, JsValue> {
        if v.is_null() || v.is_undefined() {
            return Ok(vec![]);
        }
        if !Array::is_array(v) && !v.is_instance_of::<Uint8Array>() {
            return Err(bad("Expected a list"));
        }
        Array::from(v).iter().map(|item| read(&item)).collect()
    }
    fn js(&self) -> JsValue {
        let items: Array = self.iter().map(Model::js).collect();
        if T::BYTE {
            Uint8Array::new(&items).into()
        } else {
            items.into()
        }
    }
}
impl<const N: usize> Model for [u8; N] {
    fn read(v: &JsValue) -> Result<Self, JsValue> {
        let bytes = Uint8Array::new(v);
        bytes
            .to_vec()
            .try_into()
            .map_err(|_| bad("Invalid byte array length"))
    }
    fn js(&self) -> JsValue {
        Uint8Array::from(&self[..]).into()
    }
}
impl<K: Model + Ord, T: Model> Model for BTreeMap<K, T> {
    fn read(v: &JsValue) -> Result<Self, JsValue> {
        if v.is_null() || v.is_undefined() {
            return Ok(Self::new());
        }
        Object::keys(&Object::from(v.clone()))
            .iter()
            .map(|key| Ok((K::read(&key)?, T::read(&Reflect::get(v, &key)?)?)))
            .collect()
    }
    fn js(&self) -> JsValue {
        let obj = Object::new();
        for (key, value) in self {
            Reflect::set(&obj, &key.js(), &value.js()).unwrap();
        }
        obj.into()
    }
}
impl<T: Model> Model for datamodel::projections::Wrapper<T> {
    fn read(v: &JsValue) -> Result<Self, JsValue> {
        Ok(Self {
            metadata: read(&get(v, "metadata"))?,
            value: read(&get(v, "value"))?,
        })
    }
    fn js(&self) -> JsValue {
        let obj = pair("metadata", self.metadata.js());
        set(&obj, "value", self.value.js());
        obj
    }
}
#[allow(unused_variables)]
mod generated {
    use super::*;
    include!(concat!(env!("OUT_DIR"), "/model.rs"));
}
