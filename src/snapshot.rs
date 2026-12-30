//! All that people have set up, at one moment. They can save it to a file, take it to another Mac, and load it again.

mod text;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub(crate) use text::is_saved_state;

use crate::files::{delete, read_if_there, read_text, replace};
use crate::profiles::Chosen;
use crate::question::sentences;
use crate::words::PC;
use crate::{
    AiApps, Changes, Choice, Command, ListName, ListSource, ListsInUse, LogLimit, LogSize, Moment, OwnLists,
    ProfileName, Profiles, ProxyName, Rules, Settings, Step, StreamingAddress, StreamingSites, VERSION,
};

/// The files next to the rules that it has as they are, by how their names end. What an AI has changed isn't among them,
/// because that is about the rules that are there now, and neither are the proxies, because they can have passwords.
const FILES: [&str; 6] = ["ai-apps", "blocklists", "keep-log", "off-times", "streaming-sites", "strict"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub saved: Moment,
    /// Of Doorman.
    version: String,
    chosen: Chosen,
    /// The rules of each profile.
    profiles: BTreeMap<ProfileName, String>,
    files: BTreeMap<&'static str, String>,
    /// The lists of blocked hosts that someone has imported.
    lists: BTreeMap<ListName, String>,
    /// None if root has saved it, who has neither a menu nor a window.
    pub settings: Option<Settings>,
}

/// What people read before they load a state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preview {
    /// A sentence for each change. They continue “Doorman is trying to”.
    pub changes: Vec<String>,
    /// What else they should know, such as that there is no such app on this Mac.
    pub notes: Vec<String>,
}

impl Snapshot {
    /// What is there now. If Doorman has switched to a profile by itself, that is still the one that someone has chosen.
    pub fn of(rules: &Path, settings: Option<Settings>, now: Moment) -> io::Result<Self> {
        let in_use = Profiles::new(rules);
        let (profiles, mut chosen) = (in_use.texts()?, in_use.chosen()?);
        if !profiles.contains_key(&chosen.profile) {
            chosen.profile = in_use.current()?; // someone has removed the other one meanwhile
        }
        let file = |name| Ok((name, read_if_there(&rules.with_extension(name))?));
        let mut files = FILES.into_iter().map(file).collect::<io::Result<BTreeMap<_, _>>>()?;
        files.retain(|_, text| !text.trim().is_empty());
        let lists = OwnLists::new(rules).texts()?;
        Ok(Self { saved: now, version: VERSION.to_string(), chosen, profiles, files, lists, settings })
    }

    /// Has a Mac set up like this from now on. The settings are the user's own, so this leaves them alone.
    pub(crate) fn put(&self, rules: &Path) -> io::Result<()> {
        OwnLists::new(rules).replace(&self.lists)?;
        for name in FILES {
            let file = rules.with_extension(name);
            self.files.get(name).map_or_else(|| delete(&file), |text| replace(&file, text))?;
        }
        Profiles::new(rules).replace(&self.profiles, &self.chosen)?;
        delete(&rules.with_extension("ai-changes")) // these rules are gone
    }

    /// The text of one of its lists.
    pub fn list(&self, name: &Path) -> io::Result<String> {
        let list = self.lists.iter().find(|(list, _)| Path::new(&list.to_string()) == name);
        list.map(|(_, text)| text.clone()).ok_or_else(|| io::ErrorKind::NotFound.into())
    }

    /// An error if loading it changes nothing.
    pub fn preview(&self, present: &Self, log: Option<&LogSize>) -> Result<Preview, String> {
        let steps = self.steps_from(present);
        if steps.is_empty() {
            return Err("Doorman is already set up like this, so there is nothing to load.".to_string());
        }
        let router = || Err(io::ErrorKind::NotFound.into()); // each network has one
        let file = |name: &Path| self.list(name);
        let rules = Path::new(""); // each sentence is about one profile
        let changes = Changes { rules, now: present.saved, router: &router, file: &file, settings: None };
        let changes = sentences(&steps, &changes, log)?;
        let notes = Step { profile: None, command: Command::Do(steps) }.notes();
        let mut notes: Vec<String> = notes.lines().map(str::to_string).collect();
        // Root alone can read which proxies there are. Those that the present rules use are there.
        notes.extend(self.proxies().difference(&present.proxies()).map(|name| {
            format!(
                "Some connections go through the proxy {name} then. No file has its address, so if this {PC} doesn’t have \
                 it, add it: doorman proxy add {name} <address>"
            )
        }));
        Ok(Preview { changes, notes })
    }

    /// Those that its rules use. They can have names and passwords, so it has nothing else about them.
    fn proxies(&self) -> BTreeSet<ProxyName> {
        let rules = self.profiles.values().map(|text| text.parse::<Rules>().unwrap_or_default());
        rules.flat_map(|rules| rules.proxy_rules().filter_map(|rule| rule.proxy.clone()).collect::<Vec<_>>()).collect()
    }

    /// The commands that lead from the present state to this one. What has ended since doesn't count. Where they name a
    /// file, `list` has its text.
    pub fn steps_from(&self, present: &Self) -> Vec<Step> {
        let mut steps = self.steps_for_profiles(present);
        let commands = [
            self.commands_for_off_times(present),
            self.commands_for_lists(present),
            self.commands_for_streaming_sites(present),
            self.commands_for_ai_apps(present),
        ];
        steps.extend(commands.into_iter().flatten().map(for_all));
        let limit = |state: &Self| LogLimit::load_from(state.file("keep-log")).unwrap_or_default();
        if limit(self) != limit(present) {
            steps.push(for_all(Command::KeepLog(limit(self).choice)));
        }
        let is_strict = |state: &Self| cfg!(windows) && state.files.contains_key("strict"); // a Mac only keeps it
        if is_strict(self) != is_strict(present) {
            steps.push(for_all(Command::Strict(is_strict(self))));
        }
        if let (Some(new), Some(old)) = (self.settings, present.settings) {
            let new = new.all().into_iter().filter(|setting| !old.all().contains(setting));
            steps.extend(new.map(|setting| for_all(Command::Set(setting))));
        }
        steps
    }

    /// First comes what makes room for something else. The profile in use can't go, so the others go last.
    fn steps_for_profiles(&self, present: &Self) -> Vec<Step> {
        let rules = |text: &String| text.parse::<Rules>().unwrap_or_default().without_past(present.saved);
        let (mut steps, mut added) = (Vec::new(), Vec::new());
        for (name, text) in &self.profiles {
            let new = rules(text);
            let step = |command: Command| Step { profile: command.is_about_rules().then(|| name.clone()), command };
            if let Some(old) = present.profiles.get(name) {
                let [away, more] = rules(old).commands_to(&new, name);
                steps.extend(away.into_iter().map(step));
                added.extend(more.into_iter().map(step));
            } else {
                let first = new.kind().first_rules().parse::<Rules>().expect("its first rules have no mistake");
                added.push(for_all(Command::AddProfile(name.clone(), new.kind())));
                added.extend(first.commands_to(&new, name).into_iter().flatten().map(step));
            }
        }
        steps.append(&mut added);
        let is_same = self.chosen.profile == present.chosen.profile;
        if !is_same {
            steps.push(for_all(Command::UseProfile(self.chosen.profile.clone())));
        }
        match (present.chosen.is_off && is_same, self.chosen.is_off) {
            // another profile turns Doorman on
            (false, true) => steps.push(for_all(Command::Off)),
            (true, false) => steps.push(for_all(Command::On)),
            _ => {}
        }
        let gone = present.profiles.keys().filter(|name| !self.profiles.contains_key(name));
        steps.extend(gone.map(|name| for_all(Command::RemoveProfile(name.clone()))));
        steps
    }

    fn commands_for_off_times(&self, present: &Self) -> Vec<Command> {
        let times = |state: &Self| {
            let rules = state.file("off-times").parse::<Rules>().unwrap_or_default().without_past(present.saved);
            rules.schedules().cloned().collect::<Vec<_>>()
        };
        compare(
            &times(present),
            &times(self),
            |time| Command::RemoveSchedule(Choice::Off, Some(time)),
            |time| Command::AddSchedule(Choice::Off, time),
        )
    }

    /// An address that is off has no effect, so nobody has to read about it.
    fn commands_for_lists(&self, present: &Self) -> Vec<Command> {
        let in_use = |state: &Self| {
            let known = ListsInUse::known_in(state.file("blocklists")).unwrap_or_default();
            known.into_iter().filter(|(_, is_in_use)| *is_in_use).map(|(source, _)| source).collect::<Vec<_>>()
        };
        let (mut old, new) = (in_use(present), in_use(self));
        let mut commands = Vec::new();
        for name in present.lists.keys().filter(|name| !self.lists.contains_key(name)) {
            let source = ListSource::Own(name.clone());
            old.retain(|other| *other != source);
            commands.push(Command::DeleteBlocklist(source));
        }
        for (name, _) in self.lists.iter().filter(|(name, text)| present.lists.get(name) != Some(text)) {
            let source = ListSource::Own(name.clone());
            commands.push(Command::ImportBlocklist(name.clone(), name.to_string().into()));
            old.push(source); // the command uses it, too
        }
        commands.extend(compare(&old, &new, Command::RemoveBlocklist, Command::AddBlocklist));
        commands
    }

    fn commands_for_streaming_sites(&self, present: &Self) -> Vec<Command> {
        let sites = |state: &Self| {
            let own = |_| StreamingSites::list_in(""); // Doorman's own list, if there is a mistake
            StreamingSites::list_in(state.file("streaming-sites")).or_else(own).unwrap_or_default()
        };
        let (old, new) = (sites(present), sites(self));
        let mut commands = Vec::new();
        for StreamingAddress { site, host, is_on, .. } in &new {
            let was_on = old.iter().any(|other| other.host == *host && other.is_on);
            match (was_on, is_on) {
                (false, true) => commands.push(Command::AddStreamingSite(site.clone(), Some(host.clone()))),
                (true, false) => commands.push(Command::RemoveStreamingSite(site.clone(), Some(host.clone()))),
                _ => {}
            }
        }
        for StreamingAddress { site, host, .. } in old.iter().filter(|address| address.is_on) {
            if new.iter().all(|other| other.host != *host) {
                commands.push(Command::DeleteStreamingSite(site.clone(), host.clone()));
            }
        }
        commands
    }

    fn commands_for_ai_apps(&self, present: &Self) -> Vec<Command> {
        let apps = |state: &Self| AiApps::list_in(state.file("ai-apps")).unwrap_or_default();
        compare(&apps(present), &apps(self), Command::RemoveAiApp, Command::AddAiApp)
    }

    /// Nothing if it has none.
    fn file(&self, name: &str) -> &str {
        self.files.get(name).map_or("", String::as_str)
    }
}

fn for_all(command: Command) -> Step {
    Step { profile: None, command }
}

fn compare<T: Clone + PartialEq>(
    old: &[T],
    new: &[T],
    remove: impl Fn(T) -> Command,
    add: impl Fn(T) -> Command,
) -> Vec<Command> {
    let gone = old.iter().filter(|item| !new.contains(item)).cloned().map(remove);
    gone.chain(new.iter().filter(|item| !old.contains(item)).cloned().map(add)).collect()
}

/// The states that Doorman has saved by itself before it replaced them, each in a file with its time as the name.
pub struct Snapshots {
    folder: PathBuf,
}

impl Snapshots {
    /// They shouldn't grow without end.
    const MOST: usize = 5;

    /// From before someone has loaded another state or reset the rules, such as in `/etc/doorman.saved`.
    pub fn of_mac(rules: &Path) -> Self {
        Self { folder: rules.with_extension("saved") }
    }

    /// From before someone has reset their settings, which needs no administrator.
    pub fn of_user(folder: &Path) -> Self {
        Self { folder: folder.join("saved") }
    }

    /// The latest first.
    pub fn list(&self) -> Vec<(Moment, PathBuf)> {
        let files = fs::read_dir(&self.folder).into_iter().flatten().filter_map(|entry| Some(entry.ok()?.path()));
        // Of those within the same second, the number in the name tells the order. See `add`.
        let number = |file: &Path| file.file_stem()?.to_str()?.split('-').nth(4)?.parse::<usize>().ok();
        let read = |file: PathBuf| {
            let (_, saved) = text::source(&read_text(&file).ok()?)?;
            Some((saved, number(&file), file))
        };
        let mut states: Vec<_> = files.filter_map(read).collect();
        states.sort();
        states.into_iter().rev().map(|(saved, _, file)| (saved, file)).collect()
    }

    /// Returns its file.
    pub fn add(&self, state: &Snapshot) -> io::Result<PathBuf> {
        fs::create_dir_all(&self.folder)?;
        let time = state.saved.to_string().replace(' ', "-").replace(':', "");
        let more = (2..).map(|number| format!("{time}-{number}.txt")); // such as those of a script
        let mut names = [format!("{time}.txt")].into_iter().chain(more).map(|name| self.folder.join(name));
        let file = names.find(|file| !file.exists()).expect("numbers don't end");
        replace(&file, &state.to_string())?;
        self.list().iter().skip(Self::MOST).try_for_each(|(_, old)| delete(old))?;
        Ok(file)
    }
}
