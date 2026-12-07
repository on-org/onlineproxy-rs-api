//! The optional HTTP front of the mock (feature `mock`): a local `wiremock` server whose one responder
//! hands every `/api/` request to the same dispatcher as the in-process transport.

use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

use super::{MockRequest, Shared, api_path, lowercase_headers};
use crate::transport::Method;

pub(super) struct Server(MockServer);

impl Server {
    pub(super) async fn start(shared: Shared) -> Self {
        let server = MockServer::start().await;
        Mock::given(wiremock::matchers::path_regex(r"^/api/"))
            .respond_with(Responder(shared))
            .mount(&server)
            .await;
        Self(server)
    }

    pub(super) fn base_url(&self) -> String {
        format!("{}/api/", self.0.uri())
    }
}

struct Responder(Shared);

impl Respond for Responder {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let method = match request.method.as_str().to_ascii_uppercase().as_str() {
            "POST" => Method::Post,
            "PUT" => Method::Put,
            _ => Method::Get,
        };
        let headers: Vec<(&str, &str)> = request
            .headers
            .iter()
            .filter_map(|(k, v)| Some((k.as_str(), v.to_str().ok()?)))
            .collect();
        let mock_request = MockRequest::new(
            method,
            api_path(request.url.path()),
            request.url.query_pairs().into_owned().collect(),
            Some(request.body.as_slice()).filter(|b| !b.is_empty()),
            lowercase_headers(headers),
        );
        let response = self.0.dispatch(mock_request);
        let mut template = ResponseTemplate::new(response.status);
        let mut content_type = None;
        for (name, value) in &response.headers {
            if name.eq_ignore_ascii_case("content-type") {
                content_type = Some(value.clone());
            } else {
                template = template.insert_header(name.as_str(), value.as_str());
            }
        }
        if response.status != 204 {
            let mime = content_type.unwrap_or_else(|| "application/octet-stream".into());
            template = template.set_body_raw(response.body, &mime);
        }
        template
    }
}
