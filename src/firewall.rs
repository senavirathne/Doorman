use std::collections::HashMap;
use std::io;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt, copy_bidirectional};
use tokio::net::{TcpListener, TcpSocket, TcpStream, UnixListener};
use tokio::sync::{OnceCell, watch};
use tokio::task::spawn_blocking;
use tokio::time::{sleep, timeout};

use crate::recent::Recent;
use crate::{Action, App, AppPath, Connection, Destination, Host, Hostname, Rule, Rules, RulesFile, requested_host};

/// How long an app gets to name its host. In some protocols, such as SMTP, the server speaks first.
const FIRST_BYTES_TIMEOUT: Duration = Duration::from_secs(1);
const FIRST_BYTES_LIMIT: usize = 64 * 1024;
const RULES_CHECK_INTERVAL: Duration = Duration::from_secs(1);
/// Accepting a connection most likely fails for lack of file descriptors, until other connections close.
const RETRY_INTERVAL: Duration = Duration::from_millis(100);

/// What the firewall needs from macOS.
pub trait Mac: Send + Sync + 'static {
    /// The app that has this end of a connection, and the address it wants.
    fn origin(&self, app_end: SocketAddr) -> io::Result<Origin>;

    /// Shows an alert and waits for the answer. None if nobody answers.
    fn ask(&self, connection: &Connection) -> Option<Answer>;

    fn log(&self, message: &str);
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Origin {
    pub app: AppPath,
    pub address: SocketAddr,
}

/// The answer to an alert.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Answer {
    pub action: Action,
    pub scope: Scope,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// The connections that wait for this answer.
    Now,
    /// The app's connections to the same host, from now on.
    Host,
    /// All of the app's connections, from now on.
    Everything,
}

impl Answer {
    /// The rule that remembers this answer about an app and a host. None if it's only for now.
    pub fn rule(self, app: &AppPath, host: &Host) -> Option<Rule> {
        let host = match self.scope {
            Scope::Now => return None,
            Scope::Host => host.clone(),
            Scope::Everything => Host::Any,
        };
        let app = App::At(app.bundle());
        Some(Rule { action: self.action, app, destination: Destination { host, port: None } })
    }
}

/// Decides on connections by the rules, asks when no rule matches, and relays the allowed ones.
pub struct Firewall<M> {
    mac: M,
    file: RulesFile,
    last_good: Mutex<Rules>,
    one_alert_at_a_time: tokio::sync::Mutex<()>,
    questions: Mutex<Questions>,
    recent: Mutex<Recent>,
    rule_changes: watch::Sender<()>,
}

/// The questions nobody has answered yet. Connections with the same question share the answer.
type Questions = HashMap<(AppPath, Destination), Arc<OnceCell<Action>>>;

impl<M: Mac> Firewall<M> {
    pub fn new(mac: M, file: RulesFile) -> Self {
        Self {
            mac,
            file,
            last_good: Mutex::default(),
            one_alert_at_a_time: tokio::sync::Mutex::default(),
            questions: Mutex::default(),
            recent: Mutex::default(),
            rule_changes: watch::Sender::default(),
        }
    }

    /// Handles every connection that macOS redirects to the listener.
    pub async fn guard(self: Arc<Self>, listener: TcpListener) {
        loop {
            match listener.accept().await {
                Ok((app, _)) => drop(tokio::spawn(self.clone().handle(app))),
                Err(error) => {
                    self.mac.log(&format!("can't accept a connection: {error}"));
                    sleep(RETRY_INTERVAL).await;
                }
            }
        }
    }

    /// Writes the latest connections to everyone who connects to the listener. `recent_connections` reads them.
    pub async fn show_recent(self: Arc<Self>, listener: UnixListener) {
        loop {
            let Ok((mut reader, _)) = listener.accept().await else {
                sleep(RETRY_INTERVAL).await;
                continue;
            };
            let recent = self.recent.lock().unwrap().to_string();
            // One that doesn't read keeps the next one waiting for a second at most.
            let _ = timeout(Duration::from_secs(1), reader.write_all(recent.as_bytes())).await;
        }
    }

    /// Ends open connections soon after a change that blocks them, such as another profile. Never returns.
    pub async fn watch_rules(self: Arc<Self>) {
        let mut last = None;
        loop {
            // A mistake in the file changes nothing.
            if let Ok(rules) = self.file.load()
                && last.as_ref() != Some(&rules)
            {
                last = Some(rules);
                self.rule_changes.send_replace(());
            }
            sleep(RULES_CHECK_INTERVAL).await;
        }
    }

    async fn handle(self: Arc<Self>, mut app: TcpStream) {
        if self.serve(&mut app).await.is_err() {
            // Tells the app that the connection failed. A normal close would look like the end of the data.
            let _ = app.set_zero_linger();
        }
    }

    async fn serve(self: &Arc<Self>, app: &mut TcpStream) -> io::Result<()> {
        let app_end = app.peer_addr()?;
        let origin = self.mac.origin(app_end).inspect_err(|error| {
            self.mac.log(&format!("block: can't tell which app is at {app_end}: {error}"));
        })?;
        let (first_bytes, host) = first_bytes(app).await?;
        let connection = Connection { app: origin.app, host, address: origin.address };
        let rule_changes = self.rule_changes.subscribe(); // before the decision, so none goes unnoticed
        let action = match self.rule_for(&connection) {
            Some(action) => action,
            None => self.ask(&connection).await,
        };
        self.report(action, &connection);
        if action == Action::Block {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        tokio::select! {
            result = relay(app, app_end, &first_bytes, connection.address) => result,
            () = self.becomes_blocked(&connection, rule_changes) => {
                self.report(Action::Block, &connection);
                Err(io::ErrorKind::PermissionDenied.into())
            }
        }
    }

    fn report(&self, action: Action, connection: &Connection) {
        let destination = Destination::of(connection);
        self.mac.log(&format!("{action} {} {destination}", connection.app));
        self.recent.lock().unwrap().add(Rule { action, app: App::At(connection.app.bundle()), destination });
    }

    async fn becomes_blocked(&self, connection: &Connection, mut rule_changes: watch::Receiver<()>) {
        while rule_changes.changed().await.is_ok() && self.rule_for(connection) != Some(Action::Block) {}
    }

    /// Reads the file each time, so an edit applies at once. A mistake in it leaves the last good rules in force.
    fn rule_for(&self, connection: &Connection) -> Option<Action> {
        let mut rules = self.last_good.lock().unwrap();
        match self.file.load() {
            Ok(current) => *rules = current,
            Err(error) => self.mac.log(&error.to_string()),
        }
        rules.decide(connection)
    }

    async fn ask(self: &Arc<Self>, connection: &Connection) -> Action {
        let question = (connection.app.bundle(), Destination::of(connection));
        let answer = self.questions.lock().unwrap().entry(question.clone()).or_default().clone();
        let show_alert = || async {
            let action = self.show_alert(connection).await;
            self.questions.lock().unwrap().remove(&question);
            action
        };
        *answer.get_or_init(show_alert).await
    }

    async fn show_alert(self: &Arc<Self>, connection: &Connection) -> Action {
        let _turn = self.one_alert_at_a_time.lock().await;
        // The answer to the alert before this one may cover this connection too.
        if let Some(action) = self.rule_for(connection) {
            return action;
        }
        let (firewall, about) = (self.clone(), connection.clone());
        let answer = spawn_blocking(move || firewall.mac.ask(&about)).await.ok().flatten();
        let Some(answer) = answer else { return Action::Block };
        if let Some(rule) = answer.rule(&connection.app, &Destination::of(connection).host)
            && let Err(error) = self.file.change(|rules| rules.add(rule))
        {
            self.mac.log(&format!("can't save the answer: {error}"));
        }
        answer.action
    }
}

/// Reads until the app has named its host, or has had its chance to.
async fn first_bytes(app: &mut TcpStream) -> io::Result<(Vec<u8>, Option<Hostname>)> {
    let mut bytes = Vec::with_capacity(4096);
    let read = async {
        while app.read_buf(&mut bytes).await? > 0 && bytes.len() < FIRST_BYTES_LIMIT {
            if let Ok(host) = requested_host(&bytes) {
                return Ok(host);
            }
        }
        Ok(None)
    };
    let host = timeout(FIRST_BYTES_TIMEOUT, read).await.unwrap_or(Ok(None));
    host.map(|host| (bytes, host))
}

async fn relay(app: &mut TcpStream, app_end: SocketAddr, first_bytes: &[u8], address: SocketAddr) -> io::Result<()> {
    let socket = if address.is_ipv4() { TcpSocket::new_v4()? } else { TcpSocket::new_v6()? };
    // The app's own address, so the traffic leaves through the network the app chose, such as a VPN.
    socket.bind(SocketAddr::new(app_end.ip(), 0))?;
    let mut server = socket.connect(address).await?;
    app.set_nodelay(true)?;
    server.set_nodelay(true)?;
    let relayed = async {
        server.write_all(first_bytes).await?;
        copy_bidirectional(app, &mut server).await
    };
    if let Err(error) = relayed.await {
        let _ = server.set_zero_linger();
        return Err(error);
    }
    Ok(())
}
