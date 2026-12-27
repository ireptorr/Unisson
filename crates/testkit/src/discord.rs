//! Un faux Discord, qui écoute là où l'application le cherche et retient ce qu'on lui fait afficher.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{UnixListener, UnixStream};
use tokio::runtime::Runtime;

use crate::PATIENCE;

pub struct FakeDiscord {
    /// Chaque activité reçue, `null` quand le profil est effacé.
    shown: Arc<Mutex<Vec<Value>>>,
    _runtime: Runtime,
}

async fn read(stream: &mut UnixStream) -> std::io::Result<(u32, Value)> {
    let kind = stream.read_u32_le().await?;
    let mut body = vec![0; stream.read_u32_le().await? as usize];
    stream.read_exact(&mut body).await?;
    Ok((kind, serde_json::from_slice(&body).unwrap()))
}

async fn write(stream: &mut UnixStream, kind: u32, body: Value) -> std::io::Result<()> {
    let body = body.to_string();
    stream.write_u32_le(kind).await?;
    stream.write_u32_le(u32::try_from(body.len()).unwrap()).await?;
    stream.write_all(body.as_bytes()).await
}

async fn talk(mut stream: UnixStream, shown: Arc<Mutex<Vec<Value>>>) -> std::io::Result<()> {
    let (kind, greeting) = read(&mut stream).await?;
    assert_eq!((kind, &greeting["v"]), (0, &json!(1)));
    assert!(greeting["client_id"].as_str().unwrap().bytes().all(|byte| byte.is_ascii_digit()));
    write(&mut stream, 1, json!({ "cmd": "DISPATCH", "evt": "READY" })).await?;
    write(&mut stream, 3, json!({ "ping": 1 })).await?;
    loop {
        let (kind, order) = read(&mut stream).await?;
        if kind == 4 {
            assert_eq!(order, json!({ "ping": 1 }));
            continue;
        }
        assert_eq!((kind, &order["cmd"]), (1, &json!("SET_ACTIVITY")));
        shown.lock().unwrap().push(order["args"]["activity"].clone());
        write(&mut stream, 1, json!({ "cmd": "SET_ACTIVITY", "evt": null, "nonce": order["nonce"] })).await?;
    }
}

impl FakeDiscord {
    pub fn open(path: &Path) -> Self {
        let runtime = Runtime::new().unwrap();
        let shown = Arc::<Mutex<Vec<Value>>>::default();
        let inside = runtime.enter();
        let listener = UnixListener::bind(path).unwrap();
        drop(inside);
        let seen = Arc::clone(&shown);
        runtime.spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(talk(stream, Arc::clone(&seen)));
            }
        });
        Self { shown, _runtime: runtime }
    }

    pub fn shown(&self) -> Vec<Value> {
        self.shown.lock().unwrap().clone()
    }

    /// Attend que le profil montre ce qui convient.
    #[track_caller]
    pub fn wait(&self, what: &str, ready: impl Fn(&Value) -> bool) -> Value {
        let end = Instant::now() + PATIENCE;
        loop {
            let shown = self.shown();
            if let Some(last) = shown.last().filter(|last| ready(last)) {
                return last.clone();
            }
            assert!(Instant::now() < end, "Discord ne montre pas « {what} » : {shown:?}");
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
    }
}
