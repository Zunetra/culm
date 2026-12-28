// === Outgoing requests

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use ureq::Agent;
use ureq::config::IpFamily;

const RESOLVE: Duration = Duration::from_secs(10);
const CONNECT: Duration = Duration::from_secs(5);
const CONNECT_IPV4: Duration = Duration::from_secs(20);
const RESPONSE: Duration = Duration::from_secs(30);
const BODY: Duration = Duration::from_secs(60);

/// Set once IPv4 has worked where the first attempt did not, so a long list of lookups pays for a broken IPv6 route only once.
static IPV4_ONLY: AtomicBool = AtomicBool::new(false);

/// Sends a request, and sends it again over IPv4 alone when no connection could be made.
///
/// ureq shares one connect timeout between every address of a host, halving it each time, so behind a few dead IPv6 addresses the first IPv4 one gets too little time to connect.
/// `send` may run twice, so it must be safe to repeat.
pub fn with_ipv4_fallback<T>(
    send: impl Fn(&Agent) -> Result<T, ureq::Error>,
) -> Result<T, ureq::Error> {
    if IPV4_ONLY.load(Ordering::Relaxed) {
        return send(ipv4_agent());
    }
    let (result, fell_back) = first_or_second(|| send(any_agent()), || send(ipv4_agent()));
    if fell_back && result.is_ok() {
        IPV4_ONLY.store(true, Ordering::Relaxed);
    }
    return result;
}

/// Runs `second` only when `first` never connected, and says whether it did.
fn first_or_second<T>(
    first: impl FnOnce() -> Result<T, ureq::Error>,
    second: impl FnOnce() -> Result<T, ureq::Error>,
) -> (Result<T, ureq::Error>, bool) {
    return match first() {
        Err(error) if never_connected(&error) => (second(), true),
        result => (result, false),
    };
}

fn never_connected(error: &ureq::Error) -> bool {
    return matches!(
        error,
        ureq::Error::Io(_)
            | ureq::Error::ConnectionFailed
            | ureq::Error::Timeout(ureq::Timeout::Connect)
    );
}

fn any_agent() -> &'static Agent {
    static AGENT: OnceLock<Agent> = OnceLock::new();
    return AGENT.get_or_init(|| agent(IpFamily::Any, CONNECT));
}

fn ipv4_agent() -> &'static Agent {
    static AGENT: OnceLock<Agent> = OnceLock::new();
    return AGENT.get_or_init(|| agent(IpFamily::Ipv4Only, CONNECT_IPV4));
}

fn agent(family: IpFamily, connect: Duration) -> Agent {
    let config = Agent::config_builder()
        .ip_family(family)
        .timeout_resolve(Some(RESOLVE))
        .timeout_connect(Some(connect))
        .timeout_recv_response(Some(RESPONSE))
        .timeout_recv_body(Some(BODY))
        .build();
    return Agent::new_with_config(config);
}

// === Tests

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_connect_timeout_is_tried_again() {
        let (result, fell_back) = first_or_second(
            || Err(ureq::Error::Timeout(ureq::Timeout::Connect)),
            || Ok("ipv4"),
        );
        assert_eq!(result.unwrap(), "ipv4");
        assert!(fell_back);
    }

    #[test]
    fn an_answer_from_the_server_is_final() {
        let (result, fell_back) = first_or_second(
            || Err::<(), _>(ureq::Error::StatusCode(404)),
            || panic!("a server that answered must not be asked again"),
        );
        assert!(matches!(result, Err(ureq::Error::StatusCode(404))));
        assert!(!fell_back);
    }

    #[test]
    fn every_agent_gives_up_on_a_dead_connection() {
        for agent in [any_agent(), ipv4_agent()] {
            let timeouts = agent.config().timeouts();
            assert!(timeouts.resolve.is_some());
            assert!(timeouts.connect.is_some());
            assert!(timeouts.recv_response.is_some());
            assert!(timeouts.recv_body.is_some());
        }
    }
}
