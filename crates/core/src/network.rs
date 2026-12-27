//! Le serveur mandataire choisi dans les réglages. Sans choix, celui de Windows sert tout seul.

use url::Url;

/// L'adresse écrite par l'utilisateur, remise en forme. `None` si elle ne désigne pas un serveur mandataire.
pub fn clean_proxy(text: &str) -> Option<String> {
    let text = text.trim();
    let url = Url::parse(text).ok().filter(|url| url.has_host()).or_else(|| Url::parse(&format!("http://{text}")).ok())?;
    let known = matches!(url.scheme(), "http" | "https" | "socks4" | "socks5");
    // Chromium ne sait pas lire un mot de passe dans cette adresse.
    let plain = url.username().is_empty() && url.password().is_none();
    (known && plain).then(|| {
        let port = url.port_or_known_default().unwrap_or(1080);
        url.host_str().map(|host| format!("{}://{host}:{port}", url.scheme()))
    })?
}

pub fn through(builder: reqwest::ClientBuilder, proxy: Option<&str>) -> reqwest::ClientBuilder {
    // Le petit serveur local et les essais restent joignables directement.
    let direct = || reqwest::NoProxy::from_string("127.0.0.1,localhost");
    match proxy.and_then(|proxy| reqwest::Proxy::all(proxy).ok()) {
        Some(proxy) => builder.proxy(proxy.no_proxy(direct())),
        None => builder,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lit_l_adresse_d_un_serveur_mandataire() {
        assert_eq!(clean_proxy(" 10.0.0.1:3128 ").as_deref(), Some("http://10.0.0.1:3128"));
        assert_eq!(clean_proxy("proxy.exemple.fr").as_deref(), Some("http://proxy.exemple.fr:80"));
        assert_eq!(clean_proxy("socks5://a.fr").as_deref(), Some("socks5://a.fr:1080"));
        for refused in ["", "ftp://a.fr", "http://lea:mdp@a.fr:80", "http://"] {
            assert_eq!(clean_proxy(refused), None, "{refused}");
        }
    }
}
