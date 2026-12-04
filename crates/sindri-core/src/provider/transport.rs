#![allow(clippy::result_large_err)]

use std::fmt;

use rig_core::http_client::{
    Bytes, Error, HeaderValue, HttpClientExt, LazyBody, MultipartForm, Request, Response,
    StreamingResponse,
};

const SESSION: &str = "{session}";

#[derive(Clone)]
pub struct Http<C> {
    inner: C,
    headers: Vec<(String, String)>,
    session: Option<String>,
}

impl Http<()> {
    pub fn new(headers: Vec<(String, String)>) -> Http<()> {
        Http {
            inner: (),
            headers,
            session: None,
        }
    }

    pub fn session(self, session: impl Into<String>) -> Http<()> {
        Http {
            inner: self.inner,
            headers: self.headers,
            session: Some(session.into()),
        }
    }
}

impl<C> Http<C> {
    pub fn over<D>(self, inner: D) -> Http<D> {
        Http {
            inner,
            headers: self.headers,
            session: self.session,
        }
    }

    fn dress<T>(&self, mut request: Request<T>) -> Result<Request<T>, Error> {
        for (name, value) in &self.headers {
            let name = http::HeaderName::try_from(name.as_str()).map_err(Error::instance)?;
            let value = HeaderValue::from_str(&self.expanded(value))?;
            request.headers_mut().append(name, value);
        }
        Ok(request)
    }

    fn expanded(&self, value: &str) -> String {
        match &self.session {
            Some(session) => value.replace(SESSION, session),
            None => value.to_owned(),
        }
    }
}

impl<C> fmt::Debug for Http<C> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Http")
            .field("headers", &self.headers.len())
            .field("session", &self.session.is_some())
            .finish_non_exhaustive()
    }
}

impl<C: HttpClientExt + Clone + 'static> HttpClientExt for Http<C> {
    fn send<T, U>(
        &self,
        request: Request<T>,
    ) -> impl Future<Output = Result<Response<LazyBody<U>>, Error>> + Send + 'static
    where
        T: Into<Bytes> + Send,
        U: From<Bytes> + Send + 'static,
    {
        let dressed = self.dress(request).map(|request| request.map(Into::into));
        let inner = self.inner.clone();
        async move { inner.send::<Bytes, U>(dressed?).await }
    }

    fn send_multipart<U>(
        &self,
        request: Request<MultipartForm>,
    ) -> impl Future<Output = Result<Response<LazyBody<U>>, Error>> + Send + 'static
    where
        U: From<Bytes> + Send + 'static,
    {
        let dressed = self.dress(request);
        let inner = self.inner.clone();
        async move { inner.send_multipart::<U>(dressed?).await }
    }

    fn send_streaming<T>(
        &self,
        request: Request<T>,
    ) -> impl Future<Output = Result<StreamingResponse, Error>> + Send
    where
        T: Into<Bytes> + Send,
    {
        let dressed = self.dress(request).map(|request| request.map(Into::into));
        let inner = self.inner.clone();
        async move { inner.send_streaming::<Bytes>(dressed?).await }
    }
}
