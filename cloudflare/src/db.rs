//! The subset of the native SQL interface used by the shared mailbox.
//! All calls are synchronous, on the Durable Object's current transaction.
use js_sys::{Array, ArrayBuffer, Function, Uint8Array};
use suprowire::Error;
use wasm_bindgen::{JsCast, JsValue};

pub const CHUNK: usize = 512 * 1024;
pub struct Connection(pub Function, pub Option<Function>);
pub enum DbError {
    Empty,
    Storage,
}
pub type Result<T> = std::result::Result<T, DbError>;

impl From<DbError> for Error {
    fn from(_: DbError) -> Self {
        Error::new(
            503,
            "storage_unavailable",
            "Storage temporarily unavailable.",
        )
    }
}

pub trait OptionalExtension<T> {
    fn optional(self) -> Result<Option<T>>;
}
impl<T> OptionalExtension<T> for Result<T> {
    fn optional(self) -> Result<Option<T>> {
        match self {
            Err(DbError::Empty) => Ok(None),
            other => other.map(Some),
        }
    }
}

pub trait Bind {
    fn bind(&self) -> JsValue;
}
impl Bind for str {
    fn bind(&self) -> JsValue {
        self.into()
    }
}
impl Bind for String {
    fn bind(&self) -> JsValue {
        self.as_str().into()
    }
}
impl Bind for i64 {
    fn bind(&self) -> JsValue {
        (*self as f64).into()
    }
}
impl Bind for bool {
    fn bind(&self) -> JsValue {
        i32::from(*self).into()
    }
}
impl Bind for [u8] {
    fn bind(&self) -> JsValue {
        Uint8Array::from(self).buffer().into()
    }
}
impl<T: Bind + ?Sized> Bind for &T {
    fn bind(&self) -> JsValue {
        (**self).bind()
    }
}

pub trait Params {
    fn bindings(self) -> Array;
}
impl<T: Bind, const N: usize> Params for [T; N] {
    fn bindings(self) -> Array {
        self.iter().map(Bind::bind).collect()
    }
}
impl Params for Array {
    fn bindings(self) -> Array {
        self
    }
}
macro_rules! params {
    () => { js_sys::Array::new() };
    ($($value:expr),+ $(,)?) => {{
        let args = js_sys::Array::new();
        $(args.push(&$crate::db::Bind::bind(&$value));)+
        args
    }};
}
pub(crate) use params;

pub trait Column: Sized {
    fn read(value: JsValue) -> Result<Self>;
}
impl Column for String {
    fn read(value: JsValue) -> Result<Self> {
        value.as_string().ok_or(DbError::Storage)
    }
}
impl Column for Option<String> {
    fn read(value: JsValue) -> Result<Self> {
        if value.is_null() {
            Ok(None)
        } else {
            String::read(value).map(Some)
        }
    }
}
impl Column for i64 {
    fn read(value: JsValue) -> Result<Self> {
        if !js_sys::Number::is_safe_integer(&value) {
            return Err(DbError::Storage);
        }
        Ok(value.as_f64().ok_or(DbError::Storage)? as i64)
    }
}
impl Column for bool {
    fn read(value: JsValue) -> Result<Self> {
        Ok(i64::read(value)? != 0)
    }
}
impl Column for Vec<u8> {
    fn read(value: JsValue) -> Result<Self> {
        if !value.is_instance_of::<ArrayBuffer>() {
            return Err(DbError::Storage);
        }
        Ok(Uint8Array::new(&value).to_vec())
    }
}

pub struct Row<'a>(&'a Array);
impl Row<'_> {
    pub fn get<I: TryInto<u32>, T: Column>(&self, index: I) -> Result<T> {
        T::read(self.0.get(index.try_into().map_err(|_| DbError::Storage)?))
    }
}
pub struct Rows {
    rows: Array,
    index: u32,
    current: Array,
}
impl Rows {
    pub fn next(&mut self) -> Result<Option<Row<'_>>> {
        if self.index == self.rows.length() {
            return Ok(None);
        }
        self.current = self
            .rows
            .get(self.index)
            .dyn_into()
            .map_err(|_| DbError::Storage)?;
        self.index += 1;
        Ok(Some(Row(&self.current)))
    }
}

pub struct Statement<'a> {
    connection: &'a Connection,
    sql: String,
}

impl Connection {
    // The policy is scoped to this request. A standalone installation has
    // no authority to connect identities across independent namespaces.
    pub fn direct_recipient(
        &self,
        sender: i64,
        address: &str,
        thread: Option<&str>,
    ) -> suprowire::Result<Option<i64>> {
        let Some(authorize) = &self.1 else {
            return Ok(None);
        };
        let value = authorize
            .call3(
                &JsValue::NULL,
                &sender.bind(),
                &address.into(),
                &thread.into(),
            )
            .map_err(|error| {
                // Never turn an internal exception into a wire error.
                if let Some(text) = error.as_string()
                    && let Ok(value) = serde_json::from_str::<serde_json::Value>(&text)
                    && let (Some(status), Some(code), Some(message)) = (
                        value["status"].as_u64(),
                        value["error"]["code"].as_str(),
                        value["error"]["message"].as_str(),
                    )
                    && matches!(
                        (status, code),
                        (
                            403,
                            "sender_permission_required"
                                | "sender_owner_required"
                                | "device_not_active"
                                | "conversation_closed"
                        ) | (404, "invalid_recipient")
                    )
                {
                    return Error::new(status as u16, code, message);
                }
                Error::from(DbError::Storage)
            })?;
        Ok(Some(i64::read(value)?))
    }

    fn run(&self, sql: &str, values: impl Params) -> Result<Array> {
        self.0
            .call2(&JsValue::NULL, &sql.into(), &values.bindings())
            .map_err(|_| DbError::Storage)?
            .dyn_into()
            .map_err(|_| DbError::Storage)
    }
    pub fn prepare(&self, sql: &str) -> Result<Statement<'_>> {
        Ok(Statement {
            connection: self,
            sql: sql.to_owned(),
        })
    }
    pub fn prepare_cached(&self, sql: &str) -> Result<Statement<'_>> {
        self.prepare(sql)
    }
    pub fn execute(&self, sql: &str, values: impl Params) -> Result<usize> {
        Ok(i64::read(self.run(sql, values)?.get(1))? as usize)
    }
    pub fn query_row<T>(
        &self,
        sql: &str,
        values: impl Params,
        f: impl FnOnce(&Row<'_>) -> Result<T>,
    ) -> Result<T> {
        self.prepare(sql)?.query_row(values, f)
    }
    pub fn write_parts(&self, id: &str, bytes: &[u8]) -> Result<()> {
        for (index, part) in bytes.chunks(CHUNK).enumerate() {
            self.execute(
                "INSERT INTO file_parts(image_id,part,data) VALUES(?,?,?)",
                params![id, index as i64, part],
            )?;
        }
        Ok(())
    }
    pub fn read_parts(
        &self,
        id: &str,
        mut data: Vec<u8>,
        size: usize,
        limit: usize,
    ) -> Result<Vec<u8>> {
        if size > limit || data.len() != size.min(CHUNK) {
            return Err(DbError::Storage);
        }
        data.reserve_exact(size - data.len());
        // Read a single chunk at a time to bound memory independently of file size.
        for index in 0..size.saturating_sub(CHUNK).div_ceil(CHUNK) {
            let bytes: Vec<u8> = self.query_row(
                "SELECT data FROM file_parts WHERE image_id=? AND part=?",
                params![id, index as i64],
                |r| r.get(0),
            )?;
            if bytes.len() != CHUNK.min(size - data.len()) {
                return Err(DbError::Storage);
            }
            data.extend_from_slice(&bytes);
        }
        Ok(data)
    }
}
impl Statement<'_> {
    pub fn query(&mut self, values: impl Params) -> Result<Rows> {
        let rows = self
            .connection
            .run(&self.sql, values)?
            .get(0)
            .dyn_into()
            .map_err(|_| DbError::Storage)?;
        Ok(Rows {
            rows,
            index: 0,
            current: Array::new(),
        })
    }
    pub fn exists(&mut self, values: impl Params) -> Result<bool> {
        Ok(self.query(values)?.next()?.is_some())
    }
    pub fn query_row<T>(
        &mut self,
        values: impl Params,
        f: impl FnOnce(&Row<'_>) -> Result<T>,
    ) -> Result<T> {
        let mut rows = self.query(values)?;
        f(&rows.next()?.ok_or(DbError::Empty)?)
    }
    pub fn query_map<T>(
        &mut self,
        values: impl Params,
        mut f: impl FnMut(&Row<'_>) -> Result<T>,
    ) -> Result<impl Iterator<Item = Result<T>>> {
        let mut rows = self.query(values)?;
        let mut out = Vec::new();
        while let Some(row) = rows.next()? {
            out.push(f(&row));
        }
        Ok(out.into_iter())
    }
}
