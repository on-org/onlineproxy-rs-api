//! Async/blocking parity by construction: every section method is declared once and expands into an
//! `async fn` on [`Client`](crate::Client) and a plain `fn` on `blocking::Client`, both running the same
//! [`Call`](crate::wire::Call) built by the module-level function of the same name.

macro_rules! section_methods {
    ($section:ident {
        $( $(#[$meta:meta])* fn $name:ident($($arg:ident: $ty:ty),* $(,)?) -> $ret:ty; )*
    }) => {
        #[cfg(feature = "async")]
        impl $section<'_, crate::Client> {
            $(
                $(#[$meta])*
                pub async fn $name(&self, $($arg: $ty),*) -> crate::Result<$ret> {
                    self.0.run($name($($arg),*)).await
                }
            )*
        }

        #[cfg(feature = "blocking")]
        impl $section<'_, crate::blocking::Client> {
            $(
                $(#[$meta])*
                pub fn $name(&self, $($arg: $ty),*) -> crate::Result<$ret> {
                    self.0.run($name($($arg),*))
                }
            )*
        }
    };
}

/// The section accessors of a client (`client()`, `sale()`, `orders()`, `account()`), the same on the async
/// and the blocking client.
macro_rules! sections {
    () => {
        /// Client API (`client/v1`): balance, tariffs, buying one proxy, managing proxies, rotation.
        pub fn client(&self) -> crate::ClientApi<'_, Self> {
            crate::ClientApi(self)
        }

        /// Catalog and purchases (`v1/sale`, `v1/deferred-orders`).
        pub fn sale(&self) -> crate::Sale<'_, Self> {
            crate::Sale(self)
        }

        /// Bought orders (`v1/orders`, `v1/proxy-recoveries`).
        pub fn orders(&self) -> crate::Orders<'_, Self> {
            crate::Orders(self)
        }

        /// Balances and configuration (`v1/user`, `v1/config`).
        pub fn account(&self) -> crate::Account<'_, Self> {
            crate::Account(self)
        }
    };
}
