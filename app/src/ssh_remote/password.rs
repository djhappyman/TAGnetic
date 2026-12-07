//! Keep saved SSH passwords in the OS vault and give OpenSSH a one-shot
//! askpass connection. Neither the command line nor its environment has a secret.
use super::{RemoteError, SshTarget};
use serde::{Deserialize, Serialize};
use std::{
    ffi::OsStr,
    io::{Read, Write},
    net::{Ipv4Addr, SocketAddrV4, TcpStream},
    process::Stdio,
    time::Duration,
};
use subtle::ConstantTimeEq;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    process::Command,
    task::{self, JoinHandle},
    time::timeout,
};
use zeroize::Zeroizing;

const SERVICE: &str = "TAGnetic SSH";
const ASKPASS_ENV: &str = "TAGNETIC_SSH_ASKPASS";
const MAX_PASSWORD_BYTES: usize = 1022;
const ASKPASS_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
pub(super) struct Endpoint {
    pub(super) host: String,
    pub(super) user: String,
    pub(super) port: u16,
    pub(super) host_key_alias: Option<String>,
}

#[derive(Deserialize, Serialize)]
struct StoredLogin<P = String> {
    endpoint: Endpoint,
    password: P,
}

#[derive(Clone)]
pub(super) struct Login {
    pub(super) endpoint: Endpoint,
    password: Zeroizing<String>,
}

fn unsupported_proxy() -> RemoteError {
    RemoteError::new(
        "remote.password_proxy",
        "Use an SSH key or agent for a server configured with an SSH jump host or proxy.",
    )
}

fn credentials_unavailable() -> RemoteError {
    RemoteError::new(
        "remote.credential_store",
        "TAGnetic could not access the system credential store. Unlock it and try again.",
    )
}

fn askpass_unavailable() -> RemoteError {
    RemoteError::new(
        "remote.password_unavailable",
        "TAGnetic could not provide a password to OpenSSH. Try again or connect with an SSH key.",
    )
}

fn validate_password(secret: &str) -> Result<(), RemoteError> {
    if secret.is_empty() || secret.len() > MAX_PASSWORD_BYTES || secret.contains(['\r', '\n', '\0'])
    {
        return Err(RemoteError::new(
            "remote.password_invalid",
            "Enter a password of up to 1022 bytes without line breaks.",
        ));
    }
    Ok(())
}

impl Endpoint {
    async fn resolve(target: &SshTarget, config: Option<&OsStr>) -> Result<Self, RemoteError> {
        let mut command = target.ssh_command(config, true, None, None)?;
        let output = timeout(
            Duration::from_secs(4),
            command.kill_on_drop(true).stdin(Stdio::null()).output(),
        )
        .await
        .map_err(|_| RemoteError::timed_out())?
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                RemoteError::new(
                    "remote.ssh_missing",
                    "Install the OpenSSH client to connect to a remote library.",
                )
            } else {
                askpass_unavailable()
            }
        })?;
        if !output.status.success() {
            return Err(Self::invalid());
        }
        Self::parse(&String::from_utf8_lossy(&output.stdout))
    }

    fn invalid() -> RemoteError {
        RemoteError::new(
            "remote.password_target",
            "OpenSSH could not resolve the login. Check the SSH host, username and configuration.",
        )
    }

    fn parse(config: &str) -> Result<Self, RemoteError> {
        let value = |key| {
            config.lines().find_map(|line| {
                let (option, value) = line.split_once(' ')?;
                (option == key).then_some(value.trim())
            })
        };
        if ["proxyjump", "proxycommand"].into_iter().any(|key| {
            value(key).is_some_and(|entry| !entry.is_empty() && !entry.eq_ignore_ascii_case("none"))
        }) {
            return Err(unsupported_proxy());
        }
        let plain = |value: &&str| {
            !value.is_empty() && value.len() <= 253 && !value.contains(char::is_whitespace)
        };
        Ok(Self {
            host: value("hostname")
                .filter(plain)
                .ok_or_else(Self::invalid)?
                .to_owned(),
            user: value("user")
                .filter(plain)
                .ok_or_else(Self::invalid)?
                .to_owned(),
            port: value("port")
                .and_then(|value| value.parse().ok())
                .filter(|port| *port > 0)
                .ok_or_else(Self::invalid)?,
            host_key_alias: value("hostkeyalias").filter(plain).map(str::to_owned),
        })
    }

    fn prompt(&self) -> String {
        let host = self.host_key_alias.as_deref().unwrap_or(&self.host);
        format!("{}@{host}'s password: ", self.user)
    }
}

fn entry(profile: &str) -> Result<keyring::Entry, RemoteError> {
    if profile.is_empty()
        || profile.len() > 128
        || !profile
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return Err(RemoteError::new(
            "remote.profile",
            "This SSH profile is invalid.",
        ));
    }
    keyring::Entry::new(SERVICE, profile).map_err(|_| credentials_unavailable())
}

pub(super) async fn store(
    target: &SshTarget,
    config: Option<&OsStr>,
    profile: String,
    password: Option<String>,
) -> Result<(), RemoteError> {
    let data = if let Some(secret) = password {
        let secret = Zeroizing::new(secret);
        validate_password(&secret)?;
        let endpoint = Endpoint::resolve(target, config).await?;
        Some(Zeroizing::new(
            serde_json::to_vec(&StoredLogin {
                endpoint,
                password: secret.as_str(),
            })
            .map_err(|_| credentials_unavailable())?,
        ))
    } else {
        None
    };
    task::spawn_blocking(move || {
        let entry = entry(&profile)?;
        match data {
            Some(data) => entry.set_secret(&data),
            None => match entry.delete_credential() {
                Err(keyring::Error::NoEntry) => Ok(()),
                result => result,
            },
        }
        .map_err(|_| credentials_unavailable())
    })
    .await
    .map_err(|_| credentials_unavailable())?
}

pub(super) async fn login(
    target: &SshTarget,
    config: Option<&OsStr>,
    profile: Option<String>,
    password: Option<String>,
) -> Result<Option<Login>, RemoteError> {
    let password = password.map(Zeroizing::new);
    if password.is_none() && profile.is_none() {
        return Ok(None);
    }
    let endpoint = Endpoint::resolve(target, config).await?;
    let password = if let Some(password) = password {
        password
    } else {
        let profile = profile.expect("password login has a profile");
        let (expected, password) = task::spawn_blocking(move || {
            let secret =
                Zeroizing::new(entry(&profile)?.get_secret().map_err(|error| match error {
                    keyring::Error::NoEntry => RemoteError::new(
                        "remote.password_missing",
                        "There is no saved password. Edit this server to enter one.",
                    ),
                    _ => credentials_unavailable(),
                })?);
            let login: StoredLogin =
                serde_json::from_slice(&secret).map_err(|_| credentials_unavailable())?;
            Ok((login.endpoint, Zeroizing::new(login.password)))
        })
        .await
        .map_err(|_| credentials_unavailable())??;
        if endpoint != expected {
            return Err(RemoteError::new(
                "remote.password_target_changed",
                "This SSH login has changed. Edit the server and enter its password again.",
            ));
        }
        password
    };
    validate_password(&password)?;
    Ok(Some(Login { endpoint, password }))
}

pub(super) struct Askpass(JoinHandle<()>);

impl Drop for Askpass {
    fn drop(&mut self) {
        self.0.abort();
    }
}

impl Askpass {
    pub(super) async fn start(command: &mut Command, login: Login) -> Result<Self, RemoteError> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .map_err(|_| askpass_unavailable())?;
        let port = listener
            .local_addr()
            .map_err(|_| askpass_unavailable())?
            .port();
        let mut token = [0u8; 32];
        getrandom::fill(&mut token).map_err(|_| askpass_unavailable())?;
        let helper = std::env::current_exe().map_err(|_| askpass_unavailable())?;
        let prompt = login.endpoint.prompt();
        command
            .env("SSH_ASKPASS", helper)
            .env("SSH_ASKPASS_REQUIRE", "force")
            .env_remove("SSH_ASKPASS_PROMPT")
            .env(
                ASKPASS_ENV,
                format!(
                    "{port}:{}",
                    base64::Engine::encode(
                        &base64::engine::general_purpose::URL_SAFE_NO_PAD,
                        token
                    )
                ),
            );
        Ok(Self(task::spawn(async move {
            while let Ok((mut client, _)) = listener.accept().await {
                let allowed = timeout(ASKPASS_TIMEOUT, async {
                    let mut nonce = [0; 32];
                    client.read_exact(&mut nonce).await?;
                    let mut actual_prompt = Vec::with_capacity(prompt.len());
                    (&mut client)
                        .take(prompt.len() as u64 + 1)
                        .read_to_end(&mut actual_prompt)
                        .await?;
                    Ok::<_, std::io::Error>(
                        bool::from(nonce.ct_eq(&token)) && actual_prompt == prompt.as_bytes(),
                    )
                })
                .await;
                if matches!(allowed, Ok(Ok(true))) {
                    drop(listener);
                    let _ =
                        timeout(ASKPASS_TIMEOUT, client.write_all(login.password.as_bytes())).await;
                    break;
                }
            }
        })))
    }
}

// OpenSSH starts the same executable with its password prompt as the sole argument.
// Exit before any GUI, single-instance or logging setup.
pub(super) fn run_askpass() -> Option<bool> {
    let request = std::env::var(ASKPASS_ENV).ok()?;
    Some(forward_password(&request).is_ok())
}

fn forward_password(request: &str) -> std::io::Result<()> {
    use std::io::ErrorKind::InvalidInput;
    let bad = || std::io::Error::from(InvalidInput);
    let (port, token) = request.split_once(':').ok_or_else(bad)?;
    let port = port.parse().map_err(|_| bad())?;
    let token = base64::Engine::decode(&base64::engine::general_purpose::URL_SAFE_NO_PAD, token)
        .map_err(|_| bad())?;
    let mut args = std::env::args_os().skip(1);
    let prompt = args
        .next()
        .and_then(|arg| arg.into_string().ok())
        .ok_or_else(bad)?;
    if args.next().is_some()
        || token.len() != 32
        || !prompt.ends_with("'s password: ")
        || std::env::var_os("SSH_ASKPASS_PROMPT").is_some()
    {
        return Err(bad());
    }
    let addr = SocketAddrV4::new(Ipv4Addr::LOCALHOST, port).into();
    let mut client = TcpStream::connect_timeout(&addr, ASKPASS_TIMEOUT)?;
    client.set_read_timeout(Some(ASKPASS_TIMEOUT))?;
    client.set_write_timeout(Some(ASKPASS_TIMEOUT))?;
    client.write_all(&token)?;
    client.write_all(prompt.as_bytes())?;
    client.shutdown(std::net::Shutdown::Write)?;
    let mut password = Zeroizing::new(Vec::new());
    client
        .take(MAX_PASSWORD_BYTES as u64 + 1)
        .read_to_end(&mut password)?;
    if password.is_empty() || password.len() > MAX_PASSWORD_BYTES {
        return Err(bad());
    }
    let mut stdout = std::io::stdout().lock();
    stdout.write_all(&password)?;
    stdout.write_all(b"\n")?;
    stdout.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_the_password_prompt_and_rejects_proxy_authentication() {
        let config = "user music\nhost gift\nhostname 127.0.0.1\nport 2222\n";
        assert_eq!(
            Endpoint::parse(config).unwrap().prompt(),
            "music@127.0.0.1's password: "
        );
        for option in ["proxyjump jump", "proxycommand ssh proxy"] {
            assert_eq!(
                Endpoint::parse(&format!("{config}{option}\n"))
                    .err()
                    .unwrap()
                    .code,
                "remote.password_proxy"
            );
        }
    }

    #[tokio::test]
    async fn askpass_requires_the_exact_prompt_and_only_supplies_the_password_once() {
        let endpoint = Endpoint::parse("user music\nhostname library\nport 22\n").unwrap();
        let prompt = endpoint.prompt();
        let mut command = Command::new("ssh");
        let _askpass = Askpass::start(
            &mut command,
            Login {
                endpoint,
                password: Zeroizing::new("fixture password".to_owned()),
            },
        )
        .await
        .unwrap();
        let request = command
            .as_std()
            .get_envs()
            .find_map(|(key, value)| (key == ASKPASS_ENV).then(|| value.unwrap().to_str().unwrap()))
            .unwrap();
        let (port, token) = request.split_once(':').unwrap();
        let addr = (Ipv4Addr::LOCALHOST, port.parse::<u16>().unwrap());
        let token =
            base64::Engine::decode(&base64::engine::general_purpose::URL_SAFE_NO_PAD, token)
                .unwrap();
        let ask = |token: Vec<u8>, prompt: String| async move {
            let mut client = tokio::net::TcpStream::connect(addr).await.unwrap();
            client.write_all(&token).await.unwrap();
            client.write_all(prompt.as_bytes()).await.unwrap();
            client.shutdown().await.unwrap();
            let mut response = String::new();
            if let Err(error) = client.read_to_string(&mut response).await {
                assert_eq!(error.kind(), std::io::ErrorKind::ConnectionReset);
                assert!(response.is_empty());
            }
            response
        };
        assert!(ask(vec![0; 32], prompt.clone()).await.is_empty());
        assert!(ask(token.clone(), format!("{prompt}extra"))
            .await
            .is_empty());
        assert!(ask(token.clone(), "music@jump's password: ".to_owned())
            .await
            .is_empty());
        assert_eq!(ask(token, prompt).await, "fixture password");
        assert!(tokio::net::TcpStream::connect(addr).await.is_err());
    }

    #[test]
    fn validates_passwords_without_trimming_them() {
        assert!(validate_password(" a strong password ").is_ok());
        for password in ["", "bad\nsecond", "bad\rsecond", "bad\0second"] {
            assert!(validate_password(password).is_err());
        }
    }
}
