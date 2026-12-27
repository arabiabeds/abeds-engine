//! The sites of this server, each on hosts of its own.

use laravel::config::Section;

/// The host of a request decides which site answers, and nothing of another site is there. Every host that is not named
/// here has the portal, the Internal Control API and the partner API. A host in two lists stops the start, because its
/// routes would be there twice.
#[derive(Clone, Debug, Section)]
pub struct Sites {
    /// The hosts of the retail site, separated by commas. Without one there is no retail site.
    #[env("RETAIL_HOST", default = "")]
    pub retail: String,

    /// The hosts where our staff finds the session log and nothing else, separated by commas. The portal has the log too.
    #[env("SESSION_LOG_HOST", default = "")]
    pub session_log: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Site {
    Portal,
    Retail,
    SessionLog,
}

impl Sites {
    pub fn retail_hosts(&self) -> Vec<String> {
        hosts(&self.retail)
    }

    pub fn session_log_hosts(&self) -> Vec<String> {
        hosts(&self.session_log)
    }

    pub fn at(&self, host: &str) -> Site {
        let is_in = |names: Vec<String>| names.iter().any(|name| name.eq_ignore_ascii_case(host));
        if is_in(self.retail_hosts()) {
            Site::Retail
        } else if is_in(self.session_log_hosts()) {
            Site::SessionLog
        } else {
            Site::Portal
        }
    }
}

/// The hosts by name, also when somebody wrote them as addresses. The port does not matter: whatever stands in front of
/// the server may have another one.
fn hosts(list: &str) -> Vec<String> {
    let hosts = list.split(',').map(|host| {
        let host = host.trim().to_ascii_lowercase();
        let host = host.split_once("://").map_or(&*host, |(_, host)| host);
        let host = host.split('/').next().unwrap_or_default();
        host.rsplit_once(':').map_or(host, |(name, _)| name).to_owned()
    });
    hosts.filter(|host| !host.is_empty()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_host_may_be_written_as_an_address() {
        let sites = Sites {
            retail: " Retail.Example.com:8080, https://agents.example.com/ ,, ".to_owned(),
            session_log: "log.example.com".to_owned(),
        };
        assert_eq!(sites.retail_hosts(), ["retail.example.com", "agents.example.com"]);
        assert_eq!(sites.at("AGENTS.example.com"), Site::Retail);
        assert_eq!(sites.at("log.example.com"), Site::SessionLog);
        assert_eq!(sites.at("example.com"), Site::Portal);
    }
}
