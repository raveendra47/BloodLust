//! What the window's side of the core's work is done with.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use bloodlust_link::protocol::{
    Answer, HostCall, HostReply, Network, Proxy, ProxyMode, Request, TroubleKind, VeinOrder,
    VeinReport,
};
use tokio::runtime::{Builder, Runtime};
use tokio::sync::Mutex;

use crate::http::{Http, Part, Reply};
use crate::media;
use crate::system::{self, Keyring};
use crate::trouble::{Result, trouble, unwanted};
use crate::veins::Veins;

/// How long files may take to be closed on the way out.
const PATIENCE: Duration = Duration::from_secs(5);

/// The network, open files and the system, for the core. Dropping it ends all of that, and waits
/// until the files are closed.
pub struct Host {
    veins: Veins,
    http: Arc<Http>,
    /// One call at a time, and the others wait without a thread: while the keyring asks the
    /// person, the disk needs those.
    keyring: Arc<Mutex<Keyring>>,
    /// Where BloodLust keeps its data and optional helper tools.
    data: Arc<PathBuf>,
    /// Always there until the drop, which takes it.
    runtime: Option<Runtime>,
}

impl Host {
    /// Passwords are kept for `data` alone, the folder that the core keeps its files in. It has to
    /// be there already.
    ///
    /// `report` hears from the veins, on their threads and one at a time. It must return soon, and
    /// it must not call the host.
    pub fn start(
        data: &Path,
        report: impl Fn(VeinReport) + Send + Sync + 'static,
    ) -> io::Result<Self> {
        let runtime = Builder::new_multi_thread()
            .worker_threads(2)
            // For the disk, and for calls that take their time.
            .max_blocking_threads(32)
            .thread_stack_size(512 * 1024)
            .thread_name("veins")
            .enable_all()
            .build()?;
        // Until the core has said how the network is to be used.
        let http = Arc::new(Http::new(Network {
            user_agent: String::new(),
            proxy: Proxy {
                mode: ProxyMode::System,
                ..Proxy::default()
            },
            patience: 30,
            trust_all: false,
        }));
        let data_dir = Arc::new(data.to_path_buf());
        let veins = Veins::start(
            runtime.handle().clone(),
            Arc::clone(&http),
            Arc::clone(&data_dir),
            report,
        );
        Ok(Self {
            veins,
            http,
            keyring: Arc::new(Mutex::new(Keyring::open(data))),
            data: data_dir,
            runtime: Some(runtime),
        })
    }

    /// Hands work to the veins and returns at once.
    pub fn order(&self, order: VeinOrder) {
        self.veins.order(order);
    }

    /// Does what the core asks for and returns at once. `reply` hears of it later, on another
    /// thread. The window itself has to do [`HostCall::Leave`] with `Quit`.
    pub fn call(&self, call: HostCall, reply: impl FnOnce(HostReply) + Send + 'static) {
        let Some(runtime) = &self.runtime else {
            return;
        };
        let http = Arc::clone(&self.http);
        let keyring = Arc::clone(&self.keyring);
        let data = Arc::clone(&self.data);
        runtime.spawn(async move {
            let done = match call {
                HostCall::Look { request } => look(&http, &request).await.map(HostReply::Answer),
                HostCall::ProbeMedia { request } => {
                    wait_for(move || {
                        let found = media::probe(&request, Some(data.as_path()))?;
                        Ok(found.map_or(HostReply::Done, HostReply::Media))
                    })
                    .await
                }
                HostCall::Text { request, limit } => {
                    fetch(&http, &request, limit)
                        .await
                        .map(|(answer, bytes)| HostReply::Text {
                            answer,
                            body: String::from_utf8_lossy(&bytes).into_owned(),
                        })
                }
                HostCall::Bytes { request, limit } => {
                    fetch(&http, &request, limit)
                        .await
                        .map(|(answer, bytes)| HostReply::Bytes {
                            answer,
                            hex: crate::hex(&bytes),
                        })
                }
                HostCall::Keep { name, secret } => {
                    let mut keyring = keyring.lock_owned().await;
                    wait_for(move || keyring.keep(&name, &secret).map(|()| HostReply::Done)).await
                }
                HostCall::Recall { name } => {
                    let mut keyring = keyring.lock_owned().await;
                    wait_for(move || {
                        let secret = keyring.recall(&name)?;
                        Ok(HostReply::Secret { secret })
                    })
                    .await
                }
                other => wait_for(move || system::call(other)).await,
            };
            reply(done.unwrap_or_else(HostReply::Failed));
        });
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.veins.close(PATIENCE);
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_timeout(Duration::from_millis(100));
        }
    }
}

/// Work that takes a thread for itself until it is done.
async fn wait_for(work: impl FnOnce() -> Result<HostReply> + Send + 'static) -> Result<HostReply> {
    let done = tokio::task::spawn_blocking(work).await;
    done.unwrap_or_else(|error| Err(trouble(TroubleKind::Unable, error)))
}

/// Asks for the first byte, which also shows whether the server knows parts. Some servers stumble
/// over that question, so they are asked for the whole file then, and only the head is read.
async fn look(http: &Http, request: &Request) -> Result<Answer> {
    let Reply {
        answer, span, body, ..
    } = http.ask(request, Part::From(0, Some(1))).await?;
    let first = answer.ranges && span.is_some_and(|span| (span.from, span.until) == (0, 1));
    if first {
        body.drain().await;
        return Ok(answer);
    }
    match answer.status {
        200 | 203 => Ok(answer),
        401 | 404 | 407 | 410 | 429 | 503 => Err(refused(answer)),
        _ => {
            let answer = http.ask(request, Part::All).await?.answer;
            match answer.status {
                200 | 203 => Ok(answer),
                _ => Err(refused(answer)),
            }
        }
    }
}

async fn fetch(http: &Http, request: &Request, limit: u64) -> Result<(Answer, Vec<u8>)> {
    let reply = http.ask(request, Part::All).await?;
    if !matches!(reply.answer.status, 200 | 203) {
        return Err(refused(reply.answer));
    }
    reply.can_be_read()?;
    let Reply {
        answer, mut body, ..
    } = reply;
    let limit = usize::try_from(limit).unwrap_or(usize::MAX);
    let bytes = body.read_all(limit, http.patience()).await?;
    Ok((answer, bytes))
}

fn refused(answer: Answer) -> bloodlust_link::protocol::Trouble {
    unwanted(
        TroubleKind::Status,
        format!("HTTP {}", answer.status),
        answer,
    )
}
