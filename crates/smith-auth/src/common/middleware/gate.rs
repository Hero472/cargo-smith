//! The part shared by all middleware that lets a request pass or rejects it.

use std::pin::Pin;
use std::rc::Rc;

use actix_web::{
    Error,
    body::{EitherBody, MessageBody},
    dev::{Service, ServiceRequest, ServiceResponse, forward_ready},
};

use crate::AuthError;

/// Decides whether a request may continue.
pub trait Gate: Clone + 'static {
    /// Rejects the request by returning an error. May add request extensions.
    fn check(&self, req: &ServiceRequest) -> impl Future<Output = Result<(), AuthError>>;
}

/// Runs a [`Gate`] before the wrapped service.
pub struct GateService<S, G> {
    pub(super) service: Rc<S>,
    pub(super) gate: G,
}

impl<S, B, G> Service<ServiceRequest> for GateService<S, G>
where
    S: Service<ServiceRequest, Response = ServiceResponse<B>, Error = Error> + 'static,
    B: MessageBody + 'static,
    G: Gate,
{
    type Response = ServiceResponse<EitherBody<B>>;
    type Error = Error;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Response, Self::Error>>>>;

    forward_ready!(service);

    fn call(&self, req: ServiceRequest) -> Self::Future {
        let service = self.service.clone();
        let gate = self.gate.clone();
        Box::pin(async move {
            match gate.check(&req).await {
                Ok(()) => Ok(service.call(req).await?.map_into_left_body()),
                // A response rather than an error, so outer middleware (CORS) still applies.
                Err(err) => Ok(req.error_response(err).map_into_right_body()),
            }
        })
    }
}

/// Makes a [`Gate`] usable with `App::wrap`.
macro_rules! impl_gate_middleware {
    ($gate:ty) => {
        impl<S, B> actix_web::dev::Transform<S, actix_web::dev::ServiceRequest> for $gate
        where
            S: actix_web::dev::Service<
                    actix_web::dev::ServiceRequest,
                    Response = actix_web::dev::ServiceResponse<B>,
                    Error = actix_web::Error,
                > + 'static,
            B: actix_web::body::MessageBody + 'static,
        {
            type Response = actix_web::dev::ServiceResponse<actix_web::body::EitherBody<B>>;
            type Error = actix_web::Error;
            type Transform = $crate::common::middleware::gate::GateService<S, $gate>;
            type InitError = ();
            type Future = std::future::Ready<Result<Self::Transform, Self::InitError>>;

            fn new_transform(&self, service: S) -> Self::Future {
                std::future::ready(Ok($crate::common::middleware::gate::GateService {
                    service: std::rc::Rc::new(service),
                    gate: self.clone(),
                }))
            }
        }
    };
}
pub(crate) use impl_gate_middleware;
