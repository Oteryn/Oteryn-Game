//! Core part of `gameplay_transport::activity_runtime`, moved unchanged from `oteryn-gameplay-dispatch`.

use std::ops::Deref;
use std::sync::Arc;

/// Existing borrowed boot owners and independently owned activity runtimes use
/// the same lock API. Cloning the handle never clones a playable actor payload.
pub enum SharedOwner<'a, T> {
    Borrowed(&'a T),
    Owned(Arc<T>),
}

impl<T> Clone for SharedOwner<'_, T> {
    fn clone(&self) -> Self {
        match self {
            Self::Borrowed(value) => Self::Borrowed(value),
            Self::Owned(value) => Self::Owned(Arc::clone(value)),
        }
    }
}

impl<T> Deref for SharedOwner<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        match self {
            Self::Borrowed(value) => value,
            Self::Owned(value) => value,
        }
    }
}

impl<'a, T> From<&'a T> for SharedOwner<'a, T> {
    fn from(value: &'a T) -> Self {
        Self::Borrowed(value)
    }
}

impl<T> From<Arc<T>> for SharedOwner<'_, T> {
    fn from(value: Arc<T>) -> Self {
        Self::Owned(value)
    }
}
