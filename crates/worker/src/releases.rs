//! La dernière version de l'application, en téléchargement pour tous et publiée par GitHub seul.
//!
//! Aucun mot de passe : une publication n'est reçue qu'avec le jeton signé que
//! `unisson_release` vérifie, le même que chaque application vérifiera à son tour.

use serde::Deserialize;
use unisson_release::{FINGERPRINT_HEADER, KEYS_URL, Keys, PACKAGE_BYTES, PACKAGE_PATH, RELEASE_PATH, Release, VERSION_HEADER, Version};
use worker::{
    Date, DurableObject, Env, Fetch, Method, Request, Response, Result, SqlStorage, SqlStorageValue, State, console_error, console_log,
    durable_object, wasm_bindgen,
};

pub const OBJECT: &str = "RELEASES";
/// Une ligne de la base ne peut pas porter tout le fichier.
const PIECE: usize = 1024 * 1024;

#[durable_object]
pub struct Releases {
    sql: SqlStorage,
    keys_url: String,
}

#[derive(Deserialize)]
struct Described {
    release: String,
}

impl DurableObject for Releases {
    fn new(state: State, env: Env) -> Self {
        let sql = state.storage().sql();
        let tables = "CREATE TABLE IF NOT EXISTS latest (id INTEGER PRIMARY KEY CHECK (id = 0), release TEXT NOT NULL);
                      CREATE TABLE IF NOT EXISTS pieces (id INTEGER PRIMARY KEY, bytes BLOB NOT NULL);";
        if let Err(error) = sql.exec(tables, None) {
            console_error!("{error}");
        }
        // Remplaçable pour les essais.
        let keys_url = env.var("GITHUB_KEYS").map_or_else(|_| KEYS_URL.to_owned(), |url| url.to_string());
        Self { sql, keys_url }
    }

    async fn fetch(&self, request: Request) -> Result<Response> {
        match (request.method(), request.path().as_str()) {
            (Method::Get, RELEASE_PATH) => match self.latest()? {
                Some(release) => Response::from_json(&release),
                None => Response::error("rien de publié", 404),
            },
            (Method::Get, PACKAGE_PATH) => self.package(),
            (Method::Put, RELEASE_PATH) => self.publish(request).await,
            _ => Response::error("introuvable", 404),
        }
    }
}

impl Releases {
    fn latest(&self) -> Result<Option<Release>> {
        let rows: Vec<Described> = self.sql.exec("SELECT release FROM latest", None)?.to_array()?;
        Ok(rows.first().map(|row| serde_json::from_str(&row.release)).transpose()?)
    }

    fn package(&self) -> Result<Response> {
        let mut package = Vec::new();
        for row in self.sql.exec("SELECT bytes FROM pieces ORDER BY id", None)?.raw() {
            if let Some(SqlStorageValue::Blob(bytes)) = row?.into_iter().next() {
                package.extend(bytes);
            }
        }
        if package.is_empty() {
            return Response::error("rien de publié", 404);
        }
        let response = Response::from_bytes(package)?;
        response.headers().set("Content-Type", "application/zip")?;
        Ok(response)
    }

    async fn publish(&self, mut request: Request) -> Result<Response> {
        let header = |name: &str| request.headers().get(name).map(Option::unwrap_or_default);
        let (version, sha256) = (header(VERSION_HEADER)?, header(FINGERPRINT_HEADER)?);
        let (authorization, length) = (header("Authorization")?, header("Content-Length")?);
        let Some(proof) = authorization.strip_prefix("Bearer ") else { return Response::error("preuve absente", 401) };
        if !length.parse::<usize>().is_ok_and(|length| length <= PACKAGE_BYTES) {
            return Response::error("fichier trop gros", 413);
        }
        let package = request.bytes().await?;
        // L'empreinte est signée. La recalculer dépasserait le temps de calcul gratuit, et chaque application le fera.
        let release = Release { version, sha256, size: package.len(), proof: proof.to_owned() };

        let keys: Keys = Fetch::Url(self.keys_url.parse()?).send().await?.json().await?;
        let now = Date::now().as_millis() / 1000;
        match release.verify(&keys) {
            Ok(end) if end >= now => {}
            Ok(_) => return Response::error("preuve périmée", 401),
            Err(refused) => {
                console_error!("publication refusée : {refused}");
                return Response::error(refused.to_string(), 401);
            }
        }
        // Rien n'attend d'ici à la fin : la base ne garde jamais une moitié de version.
        let number = |release: &Release| release.version.parse::<Version>();
        let Ok(next) = number(&release) else { return Response::error("numéro de version illisible", 400) };
        if self.latest()?.is_some_and(|latest| number(&latest).is_ok_and(|latest| latest >= next)) {
            return Response::error("cette version est déjà en ligne", 409);
        }
        self.sql.exec("DELETE FROM pieces", None)?;
        for piece in package.chunks(PIECE) {
            self.sql.exec("INSERT INTO pieces (bytes) VALUES (?)", vec![SqlStorageValue::Blob(piece.to_vec())])?;
        }
        let described = SqlStorageValue::String(serde_json::to_string(&release)?);
        self.sql.exec("INSERT OR REPLACE INTO latest (id, release) VALUES (0, ?)", vec![described])?;
        console_log!("version {next} en ligne");
        Response::ok("en ligne")
    }
}
