//! Core part of `gameplay_transport::cast`, moved unchanged from `oteryn-gameplay-dispatch`.

use oteryn_gameplay_social::cast::access::CastAccessClient;
use oteryn_gameplay_social::cast::service::CastService;
use std::sync::Arc;

#[derive(Clone)]
pub struct CastNode {
    pub service: CastService,
    pub access: Arc<CastAccessClient>,
}
