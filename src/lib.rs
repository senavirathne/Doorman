//! The parts of Doorman that don't call macOS: the rules, the firewall's decisions, and reading what
//! apps and the kernel say. They build and test on Linux too.

mod about;
mod activity;
mod administrator;
mod ai;
mod approval;
mod arrange;
mod automatic;
mod blocklists;
mod calendar;
mod calls;
mod changes;
mod connect;
mod connection_log;
mod countries;
mod data_use;
mod download_speed;
mod exported;
mod firewall;
mod flows;
mod icons;
mod limit;
mod log_limit;
mod log_notice;
mod names;
mod networks;
mod news;
mod open_times;
mod options;
mod pages;
mod pattern;
mod pause;
mod profiles;
mod prompts;
mod question;
mod quic;
mod records;
mod report;
mod requested_host;
mod reset;
mod rule;
mod rules;
mod rules_file;
mod session;
mod settings;
mod signatures;
mod signer;
mod site;
mod sockets;
mod speed;
mod streaming;
mod terminal;
mod throttle;

pub use about::{About, GUIDE, ISSUES, OWN_PAGES, RELEASES, VERSION};
pub use activity::{ACTIVITY_SOCKET, Activity, RecentConnection};
pub use administrator::{administrator_answer, administrator_script};
pub use ai::{AiApps, AiChange, AiChanges, Restriction, Undo};
pub use approval::{NotChanged, change};
pub use arrange::{Column, Group, GroupBy, Order, group, groups_csv};
pub use automatic::{Automatic, Reason, Schedule, Switch, Timetable};
pub use blocklists::{
    Blocklist, BlocklistStatus, Coverage, Difference, Download, Entry, LIST_FORMAT, Line, LineCoverage, ListAddress,
    ListSource, ListsInUse, Mistake, OwnList, OwnLists, PublicList, Purpose, Subject, format_for_ai, listed,
};
pub use calendar::{Day, Days, Moment};
pub use changes::{Changes, read_list};
pub use connect::usual_source;
pub use connection_log::{Log, LoggedConnection, script_of, short_names};
pub use countries::{COUNTRIES, Countries, Country};
pub use data_use::{DataUse, DayUse, PlaceUse, size};
pub use download_speed::{AveragedOver, Downloaded};
pub use exported::{Exported, user_folder};
pub use firewall::{Answer, Firewall, Mac, Origin, Scope};
pub use flows::{Flow, OlderConnection, Stopped, connections, flows};
pub use icons::{icon_in_header, image_type};
pub use limit::{Limit, LimitUse, NewLimit, Part, Period};
pub use log_limit::{KeepLog, LogLimit, LogNotice, LogSize};
pub use names::{AppPath, Hostname, Invalid, ListName, ProfileName, SiteName};
pub use networks::{Network, Router, WayOut, routers, way_out};
pub use news::{BlockedApps, ByAi, LimitEnded, News, Paused};
pub use open_times::OpenTimes;
pub use options::{Command, HELP, LogForm, LogRequest, Options, RULES, SHORT_HELP, Step, WrongArguments};
pub use pages::{Desktop, PageAnswer, Pages};
pub use pattern::Pattern;
pub use pause::{Pause, PauseTime};
pub use profiles::{Choice, Kind, Profile, Profiles, UnknownKind};
pub use prompts::{Prompt, prompts_text};
pub use question::{Ask, Question};
pub use quic::refuse_quic;
pub use report::{CountrySummary, Filter, RuleUses, Summary, by_country, csv, is_browser, question_for_ai, summarize};
pub use requested_host::{Incomplete, http_path, http_request, requested_host};
pub use reset::Reset;
pub use rule::{Action, App, Connection, Destination, End, Host, LOCAL_NETWORKS, Range, Rule};
pub use rules::{InvalidLine, Rules};
pub use rules_file::RulesFile;
pub use settings::{MenuData, Mode, Setting, Settings, SpeedUnit, Theme};
pub use signatures::Signatures;
pub use signer::{Check, Signer, SignerQuestion, Unverified};
pub use site::Site;
pub use sockets::{Socket, older_connections, sender, sockets};
pub use speed::{Speed, SpeedLimit};
pub use streaming::{HeavyAddress, StreamingAddress, StreamingSites, heavy_addresses, typed_address, typed_site};
pub use terminal::{
    Status, ai_changes_text, blocklists_text, countries_csv, coverage_text, data_of_days_csv, data_of_hosts_text,
    data_text, rule_uses_text, schedule_text, streaming_sites_text, uninstalled_text,
};
