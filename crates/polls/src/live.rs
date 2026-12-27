//! The real server, over HTTPS.

use std::time::Duration;

use serde_json::{Value, json};

use crate::{Error, Live, Score, Server, Spec, Tally};

/// The header the presenter's token travels in: never in an address, which servers log.
const HOST_TOKEN: &str = "x-host-token";

pub struct Http;

pub(crate) fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(8)))
        .timeout_recv_response(Some(Duration::from_secs(10)))
        .timeout_recv_body(Some(Duration::from_secs(10)))
        .http_status_as_error(false)
        // Follow no redirects: the question and the token go to the address in Options only.
        .max_redirects(0)
        // The operating system's own certificate store: ureq is built without bundled roots.
        .tls_config(ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).build())
        .build()
        .into()
}

/// The reply's JSON, or the error its status means.
fn read(result: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<Value, Error> {
    let mut response = result.map_err(|_| Error::Network)?;
    let status = response.status().as_u16();
    let value: Value = response.body_mut().read_json().unwrap_or(Value::Null);
    reply(status, value)
}

pub(crate) fn reply(status: u16, value: Value) -> Result<Value, Error> {
    match status {
        200..=299 => Ok(value),
        404 if value.get("error").is_some() => Err(Error::Gone),
        410 => Err(Error::Ended),
        _ => match value.get("error").and_then(Value::as_str) {
            // The server's own short reason, cut in case something else answered at that address.
            Some(why) => Err(Error::Refused(why.chars().take(120).collect())),
            None => Err(Error::BadReply),
        },
    }
}

impl Server for Http {
    fn next(&self, base: &str, poll: &Live, spec: &Spec) -> Result<u32, Error> {
        let body = json!({"question": spec.question, "options": spec.options, "correct": spec.correct});
        let value = read(agent().post(format!("{base}/api/polls/{}/next", poll.code)).header(HOST_TOKEN, &poll.token).send_json(body))?;
        value.get("round").and_then(Value::as_u64).and_then(|r| u32::try_from(r).ok()).ok_or(Error::BadReply)
    }

    fn create(&self, base: &str, spec: &Spec, names: bool) -> Result<Live, Error> {
        let body = json!({"question": spec.question, "options": spec.options, "correct": spec.correct, "names": names});
        let value = read(agent().post(format!("{base}/api/polls")).send_json(body))?;
        serde_json::from_value(value).map_err(|_| Error::BadReply)
    }

    fn tally(&self, base: &str, poll: &Live) -> Result<Tally, Error> {
        let value = read(agent().get(format!("{base}/api/polls/{}/host", poll.code)).header(HOST_TOKEN, &poll.token).call())?;
        serde_json::from_value(value).map_err(|_| Error::BadReply)
    }

    fn close(&self, base: &str, poll: &Live, reveal: bool) -> Result<(), Error> {
        read(agent().post(format!("{base}/api/polls/{}/close", poll.code)).header(HOST_TOKEN, &poll.token).send_json(json!({"reveal": reveal})))
            .map(|_| ())
    }

    fn resume(&self, base: &str, poll: &Live, spec: &Spec, names: bool, round: u32, carry: &[Score]) -> Result<Live, Error> {
        let carry: Vec<Value> = carry.iter().map(|s| json!({"name": s.name, "points": s.points})).collect();
        let body = json!({
            "question": spec.question, "options": spec.options, "correct": spec.correct, "names": names,
            "code": poll.code, "token": poll.token, "round": round, "carry": carry,
        });
        let value = read(agent().post(format!("{base}/api/polls")).send_json(body))?;
        serde_json::from_value(value).map_err(|_| Error::BadReply)
    }

    fn unname(&self, base: &str, poll: &Live, name: &str) -> Result<(), Error> {
        read(agent().post(format!("{base}/api/polls/{}/unname", poll.code)).header(HOST_TOKEN, &poll.token).send_json(json!({"name": name})))
            .map(|_| ())
    }

    /// A poll the server no longer has is as gone as one it has just deleted.
    fn end(&self, base: &str, poll: &Live) -> Result<(), Error> {
        match read(agent().delete(format!("{base}/api/polls/{}", poll.code)).header(HOST_TOKEN, &poll.token).call()) {
            Ok(_) | Err(Error::Gone | Error::Ended) => Ok(()),
            Err(e) => Err(e),
        }
    }
}
