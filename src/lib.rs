//! The parts of Doorman that every system shares: the rules, the firewall's decisions, and reading what apps and the kernel
//! say. They build and test on macOS, Windows and Linux. Only `system` knows which one it is.

mod about;
mod activity;
mod administrator;
mod ai;
mod alert;
mod app_path;
mod approval;
mod arrange;
mod automatic;
mod blocklists;
mod calendar;
mod calls;
mod changes;
pub mod command_line;
mod companies;
mod connect;
mod connection_log;
mod contacts;
mod countries;
mod data_use;
mod direct;
mod download_speed;
mod explanation;
mod exported;
mod files;
mod firewall;
mod flows;
mod icons;
mod imitation;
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
mod problem_report;
mod problems;
mod profiles;
mod prompts;
mod protection;
mod proxy;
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
mod sign_in;
mod signatures;
mod signer;
mod site;
mod snapshot;
mod sockets;
mod speed;
mod streaming;
mod strict;
mod system;
mod terminal;
mod throttle;
mod tunnel;
mod waiting;
mod warnings;
mod words;

pub(crate) use about::ISSUES;
pub use about::{About, GUIDE, OWN_PAGES, RELEASES, VERSION};
pub use activity::{Activity, RecentConnection};
pub use administrator::{administrator_answer, administrator_script};
pub use ai::{AiApps, AiChange, AiChanges, Restriction, Undo};
pub use alert::Alert;
pub use app_path::AppPath;
pub use approval::{NotChanged, change};
pub use arrange::{Column, Group, GroupBy, Order, group, groups_csv};
pub use automatic::{Automatic, Reason, Schedule, Switch, Timetable};
pub use blocklists::{
    Blocklist, BlocklistStatus, Coverage, Difference, Download, Entry, LIST_FORMAT, Line, LineCoverage, ListAddress,
    ListSource, ListsInUse, Mistake, OwnList, OwnLists, PublicList, Purpose, Subject, format_for_ai, listed,
};
pub use calendar::{Day, Days, Moment};
pub use changes::{Changes, how_to_go_back, read_list};
pub use companies::{KnownHost, Ownership, Role, Source};
pub use connect::{connect_from, usual_source};
pub use connection_log::{Log, LoggedConnection, script_of, script_on_windows, short_names};
pub use contacts::{Contact, Relation, Tallies, contacts_csv};
pub use countries::{Countries, Country};
pub use data_use::{DataUse, DayUse, PlaceUse, size};
pub use direct::DirectRule;
pub use download_speed::{AveragedOver, Downloaded};
pub use explanation::{Advice, Cause, Explanation};
pub use exported::Exported;
pub use files::read_text;
pub use firewall::{Answer, Firewall, Origin, Scope, Server, System};
pub use flows::{Flow, OlderConnection, Stopped, connections, flows};
pub use icons::{icon_in_header, image_type};
pub use imitation::imitated;
pub use limit::{Limit, LimitUse, NewLimit, Part, Period};
pub use log_limit::{KeepLog, LogLimit, LogNotice, LogSize};
pub use names::{Hostname, Invalid, ListName, ProfileName, ProxyName, SiteName};
pub use networks::{Network, Router, WayOut, routers, way_out};
pub use news::{BlockedApps, ByAi, LimitEnded, News, Notice, Paused};
pub use open_times::OpenTimes;
pub use options::{Command, HELP, LogForm, LogRequest, Options, SHORT_HELP, Step, WrongArguments};
pub use pages::{Desktop, LETTER, PageAnswer, Pages, TASKBAR_SETTINGS, Wanted, cache_control};
pub use pattern::Pattern;
pub use pause::{Pause, PauseTime};
pub use problem_report::{Facts, Link, MailAddress, ProblemReport, REPORT_ADDRESS, State, Way, latest_connections};
pub use problems::{Problems, note_problems, without_details};
pub use profiles::{Choice, Kind, Profile, Profiles, UnknownKind};
pub use prompts::{Prompt, prompts_text};
pub use protection::{Obstacle, Protection};
pub use proxy::{Proxies, Proxy, ProxyPlace, ProxyRule, ProxyTest};
pub use question::{Ask, Question, numbered};
pub use quic::refuse_quic;
pub use report::{
    CountrySummary, Filter, RuleUses, Summary, by_country, columns, csv, is_browser, question_for_ai, summarize,
};
pub use requested_host::{Incomplete, http_path, http_request, requested_host};
pub use reset::Reset;
pub use rule::{Action, App, Connection, Destination, End, Host, LOCAL_NETWORKS, Range, Rule};
pub use rules::{InvalidLine, Rules};
pub use rules_file::RulesFile;
pub use settings::{MenuData, Mode, Setting, Settings, SpeedUnit, Theme, Warnings};
pub use sign_in::SignIn;
pub use signatures::Signatures;
pub use signer::{Check, Signer, SignerQuestion, Unverified};
pub use site::Site;
pub use snapshot::{Preview, Snapshot, Snapshots};
pub use sockets::{Socket, older_connections, sender, sockets};
pub use speed::{Speed, SpeedLimit};
pub use streaming::{HeavyAddress, StreamingAddress, StreamingSites, heavy_addresses, typed_address, typed_site};
pub use strict::StrictMode;
pub use system::{
    ACTIVITY_SOCKET, LocalClient, LocalListener, LocalStream, countries_path, create_private, is_other_user, is_root,
    problems_path, read_hidden, records_path, rules_path, user_folder,
};
pub use terminal::{
    Status, ai_changes_text, blocklists_text, countries_csv, coverage_text, data_of_days_csv, data_of_hosts_text,
    data_text, proxies_text, rule_uses_text, schedule_text, streaming_sites_text, uninstalled_text,
};
pub use tunnel::{ServerStream, Target};
pub use waiting::{InBackground, wait_for};
pub use warnings::{Dismissed, Warning, WarningKind, warnings_text};
pub use words::{BE_ADMINISTRATOR, OS, PC, WORDS_ON_WINDOWS, error_of_system, for_this_system, for_windows};
