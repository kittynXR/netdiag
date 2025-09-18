use crate::scheduler::ProbeScheduler;
use std::net::SocketAddr;
use std::sync::Arc;
use tonic::{transport::Server, Request, Response, Status};
use tonic_health::pb::health_server::{Health, HealthServer};
use tonic_health::pb::{HealthCheckRequest, HealthCheckResponse};
use tracing::info;

// Include the generated proto code
pub mod pb {
    tonic::include_proto!("grpc.health.v1");
}

pub struct ProbeServer {
    scheduler: ProbeScheduler,
}

impl ProbeServer {
    pub fn new(scheduler: ProbeScheduler) -> Self {
        Self { scheduler }
    }

    pub async fn start(self, addr: SocketAddr) -> tokio::task::JoinHandle<()> {
        let health_service = HealthService::new();

        info!("Starting gRPC server on {}", addr);

        tokio::spawn(async move {
            Server::builder()
                .add_service(HealthServer::new(health_service))
                .serve(addr)
                .await
                .expect("gRPC server failed");
        })
    }
}

#[derive(Default)]
pub struct HealthService {}

impl HealthService {
    pub fn new() -> Self {
        Self {}
    }
}

#[tonic::async_trait]
impl Health for HealthService {
    async fn check(
        &self,
        _request: Request<HealthCheckRequest>,
    ) -> Result<Response<HealthCheckResponse>, Status> {
        let response = HealthCheckResponse {
            status: pb::health_check_response::ServingStatus::Serving as i32,
        };
        Ok(Response::new(response))
    }

    type WatchStream = tokio_stream::wrappers::ReceiverStream<Result<HealthCheckResponse, Status>>;

    async fn watch(
        &self,
        _request: Request<HealthCheckRequest>,
    ) -> Result<Response<Self::WatchStream>, Status> {
        let (tx, rx) = tokio::sync::mpsc::channel(1);

        tokio::spawn(async move {
            loop {
                let response = HealthCheckResponse {
                    status: pb::health_check_response::ServingStatus::Serving as i32,
                };
                if tx.send(Ok(response)).await.is_err() {
                    break;
                }
                tokio::time::sleep(tokio::time::Duration::from_secs(5)).await;
            }
        });

        Ok(Response::new(tokio_stream::wrappers::ReceiverStream::new(
            rx,
        )))
    }
}