//! `NAME=ssm:/path` settings: the value is an AWS SSM parameter (SecureString), read once at start.
//! The function's configuration, Terraform state and the console then hold only the parameter's name.

use std::collections::BTreeMap;

use anyhow::Context;
use aws_sdk_ssm::Client;
use aws_smithy_http_client::tls::{Provider, rustls_provider::CryptoMode};

const PREFIX: &str = "ssm:";
/// `GetParameters` limit.
const PER_CALL: usize = 10;

/// Variables whose value is an `ssm:` reference → parameter name.
fn references(vars: impl Iterator<Item = (String, String)>) -> BTreeMap<String, String> {
    vars.filter_map(|(k, v)| Some((k, v.strip_prefix(PREFIX)?.to_owned())))
        .collect()
}

/// Look up every reference. Fails when any parameter is missing: a half-configured server must not start.
async fn fetch(
    ssm: &Client,
    refs: &BTreeMap<String, String>,
) -> anyhow::Result<Vec<(String, String)>> {
    let mut names: Vec<&String> = refs.values().collect();
    names.sort();
    names.dedup(); // SSM rejects duplicate names
    let mut values = BTreeMap::new();
    for chunk in names.chunks(PER_CALL) {
        let out = ssm
            .get_parameters()
            .set_names(Some(chunk.iter().map(ToString::to_string).collect()))
            .with_decryption(true)
            .send()
            .await
            .context("ssm:GetParameters")?;
        for p in out.parameters.unwrap_or_default() {
            if let (Some(name), Some(value)) = (p.name, p.value) {
                values.insert(name, value);
            }
        }
    }
    refs.iter()
        .map(|(var, name)| {
            let value = values
                .get(name)
                .with_context(|| format!("{var}: SSM parameter {name} not found"))?;
            Ok((var.clone(), value.clone()))
        })
        .collect()
}

/// When any variable is an `ssm:` reference, start this binary again (same process id) with the values in
/// its environment. 🤓 `exec` instead of `std::env::set_var`, which is `unsafe` once threads exist.
///
/// # Errors
/// AWS failure, a missing parameter, or `exec` itself failing.
pub async fn resolve_ssm_references() -> anyhow::Result<()> {
    let refs = references(std::env::vars());
    if refs.is_empty() {
        return Ok(());
    }
    let https = aws_smithy_http_client::Builder::new()
        .tls_provider(Provider::Rustls(CryptoMode::Ring))
        .build_https();
    let aws = aws_config::from_env().http_client(https).load().await;
    let values = fetch(&Client::new(&aws), &refs).await?;
    let mut me = std::process::Command::new(std::env::current_exe()?);
    me.args(std::env::args_os().skip(1)).envs(values);
    Err(std::os::unix::process::CommandExt::exec(&mut me)).context("restart with resolved secrets")
}

#[cfg(test)]
mod tests {
    use super::*;
    use aws_sdk_ssm::config::{BehaviorVersion, Credentials, Region};
    use serde_json::{Value, json};
    use wiremock::matchers::{body_partial_json, header};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn refs(v: &[(&str, &str)]) -> BTreeMap<String, String> {
        references(v.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())))
    }

    /// SSM stub: every requested name except `/missing` exists with the value `v:<name>`.
    async fn ssm() -> (MockServer, Client) {
        let server = MockServer::start().await;
        Mock::given(header("x-amz-target", "AmazonSSM.GetParameters"))
            .and(body_partial_json(json!({"WithDecryption": true})))
            .respond_with(|r: &wiremock::Request| {
                let body: Value = r.body_json().expect("json");
                let names = body["Names"].as_array().expect("names");
                assert!(names.len() <= PER_CALL);
                let (missing, found): (Vec<_>, Vec<_>) =
                    names.iter().partition(|n| *n == "/missing");
                let found: Vec<_> = found
                    .iter()
                    .map(|n| json!({"Name": n, "Value": format!("v:{}", n.as_str().expect("str"))}))
                    .collect();
                ResponseTemplate::new(200)
                    .set_body_json(json!({"Parameters": found, "InvalidParameters": missing}))
            })
            .mount(&server)
            .await;
        let http = aws_smithy_http_client::Builder::new().build_http();
        let conf = aws_sdk_ssm::Config::builder()
            .behavior_version(BehaviorVersion::latest())
            .region(Region::new("ap-southeast-4"))
            .credentials_provider(Credentials::new("a", "b", None, None, "test"))
            .endpoint_url(server.uri())
            .http_client(http)
            .build();
        (server, Client::from_conf(conf))
    }

    #[test]
    fn only_ssm_values_are_references() {
        let r = refs(&[("A", "ssm:/crk/a"), ("B", "plain"), ("C", "x ssm:/no")]);
        assert_eq!(r, BTreeMap::from([("A".into(), "/crk/a".into())]));
    }

    #[tokio::test]
    async fn resolves_more_than_one_call_and_shared_names() {
        let (_server, client) = ssm().await;
        let mut vars: Vec<(String, String)> = (0..12)
            .map(|i| (format!("V{i:02}"), format!("ssm:/p/{i}")))
            .collect();
        vars.push(("SAME".into(), "ssm:/p/0".into()));
        let got = fetch(&client, &references(vars.into_iter()))
            .await
            .expect("ok");
        assert_eq!(got.len(), 13);
        assert!(got.contains(&("V11".into(), "v:/p/11".into())));
        assert!(got.contains(&("SAME".into(), "v:/p/0".into())));
    }

    #[tokio::test]
    async fn a_missing_parameter_stops_the_start() {
        let (_server, client) = ssm().await;
        let r = refs(&[("OK", "ssm:/p/1"), ("STRIPE_SECRET_KEY", "ssm:/missing")]);
        let e = fetch(&client, &r).await.expect_err("fails");
        assert_eq!(
            e.to_string(),
            "STRIPE_SECRET_KEY: SSM parameter /missing not found"
        );
    }
}
