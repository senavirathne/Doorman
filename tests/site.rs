//! The sites that hosts belong to.

use std::collections::HashSet;

use doorman::{Destination, Host, Site, icon_in_header, image_type};

fn site(host: &str) -> (String, String) {
    let Site { name, home } = Site::of(&host.parse().unwrap());
    (name, home.to_string())
}

#[test]
fn a_host_belongs_to_the_site_that_people_know() {
    for (host, name, home) in [
        ("www.facebook.com", "Facebook", "www.facebook.com"),
        ("static.xx.fbcdn.net", "Facebook", "www.facebook.com"),
        ("instagram.fcmb1-2.fna.fbcdn.net", "Instagram", "www.instagram.com"),
        ("media-sin6-1.cdn.whatsapp.net", "WhatsApp", "web.whatsapp.com"),
        ("cdn.oaistatic.com", "ChatGPT", "chatgpt.com"),
        ("rr3---sn-npoe7ns6.googlevideo.com", "YouTube", "www.youtube.com"),
        ("youtubei.googleapis.com", "YouTube", "www.youtube.com"),
        ("fonts.googleapis.com", "Google", "www.google.com"),
        ("www.google.lk", "Google", "www.google.com"),
        ("google.co.uk", "Google", "www.google.com"),
        ("mail.google.com", "Gmail", "mail.google.com"),
    ] {
        assert_eq!(site(host), (name.to_string(), home.to_string()), "{host}");
    }
}

#[test]
fn a_rule_can_name_every_site() {
    let names: Vec<&str> =
        include_str!("../src/sites.tsv").lines().map(|line| line.split('\t').next().unwrap()).collect();
    let homes = include_str!("../src/sites.tsv").lines().map(|line| line.split('\t').nth(1).unwrap());
    for (name, home) in names.iter().zip(homes).chain([(&"www.com", "www.com"), (&"example.org", "www.example.org")]) {
        let destination: Destination = format!("site:{home}").parse().unwrap();
        assert_eq!(destination.to_string().parse(), Ok(destination.clone()), "{destination}");
        assert!(matches!(destination.host, Host::Site(site) if site.name == *name), "{home}");
    }
}

#[test]
fn another_host_belongs_to_its_domain() {
    for (host, domain) in [
        ("a.b.example.co.uk", "example.co.uk"),
        ("example.com", "example.com"),
        ("d111111abcdef8.cloudfront.net", "d111111abcdef8.cloudfront.net"),
        ("nas.local", "nas.local"),
        ("localhost", "localhost"),
        // Nobody can pretend to be another site.
        ("www.facebook.com.evil.example", "evil.example"),
        ("notfacebook.com", "notfacebook.com"),
        ("google.evil.com", "evil.com"),
        ("google.xyz", "google.xyz"),
        ("instagram.evil.com", "evil.com"),
    ] {
        assert_eq!(site(host), (domain.to_string(), domain.to_string()), "{host}");
    }
}

/// Many sites answer with a page if they have no icon.
#[test]
fn an_icon_has_to_be_an_image() {
    for (start, kind) in [
        (&b"\0\0\x01\0\x02\0\x10\x10"[..], "image/x-icon"),
        (b"\x89PNG\r\n\x1a\n....", "image/png"),
        (b"GIF89a....", "image/gif"),
        (b"\xff\xd8\xff\xe0....", "image/jpeg"),
        (b"RIFF\x10\0\0\0WEBPVP8 ", "image/webp"),
    ] {
        assert_eq!(image_type(start), Some(kind));
    }
    for other in [&b""[..], b"<!DOCTYPE html>", b"RIFF\x10\0\0\0WAVE", b"<svg onload='x'/>", b"\0\0"] {
        assert_eq!(image_type(other), None, "{other:?}");
    }
}

/// As these sites had them in December 2026.
#[test]
fn a_page_names_its_icon_in_the_header() {
    let icon =
        |header: &str| icon_in_header(&format!("<!doctype html><HEAD><title>a > b</title>{header}</head>"), "a.com");
    for (header, address) in [
        (
            r#"<link rel="icon" href="/favicon.6a3.svg" type="image/svg+xml"/><link rel="icon" href="/cdn/favicon-48x48.png" sizes="48x48"/>"#,
            "https://a.com/cdn/favicon-48x48.png",
        ),
        (
            r#"<link rel="stylesheet" href="/a.css"><link rel="shortcut icon" href="https://cdn.a.net/favicon.ico"/>"#,
            "https://cdn.a.net/favicon.ico",
        ),
        ("<link rel=apple-touch-icon href=//res.b.net/touch.png crossorigin=anonymous>", "https://res.b.net/touch.png"),
        (r#"<link href='images/icon.png?a=1&amp;b=2' REL='Icon'>"#, "https://a.com/images/icon.png?a=1&b=2"),
        (
            r#"<link rel="apple-touch-icon" href="/touch.png"><link rel="icon" href="/small.png">"#,
            "https://a.com/small.png",
        ),
    ] {
        assert_eq!(icon(header).as_deref(), Some(address), "{header}");
    }
    for none in [
        "",
        "<link rel=icon href=data:,>",
        r#"<link rel="icon" href="/logo.svg">"#,
        r#"<link rel="icon" href="http://a.com/icon.png">"#,
        r#"<link rel="icon" href="https://192.168.1.1/icon.png">"#,
        r#"<link rel="icon" href="https://a.com:8443/icon.png">"#,
        r#"<link rel="icon" href="https://me@a.com/icon.png">"#,
        r#"<link rel="icon" href="/a.png"#,
        r#"<link rel="manifest" href="/icon.png">"#,
    ] {
        assert_eq!(icon(none), None, "{none}");
    }
}

#[test]
fn a_site_without_an_icon_gets_its_letter() {
    let letter = |host: &str| Site::of(&host.parse().unwrap()).letter();
    assert!(letter("www.facebook.com").contains(">F</text>") && letter("www.example.com").contains(">E</text>"));
    assert_ne!(letter("a.example"), letter("b.example"), "each has its color");
}

#[test]
fn the_table_makes_sense() {
    let (mut names, mut hosts) = (HashSet::new(), HashSet::new());
    for line in include_str!("../src/sites.tsv").lines() {
        let [name, home, others] = line.split('\t').collect::<Vec<_>>()[..] else { panic!("{line}") };
        assert!(names.insert(name) && others.split(' ').all(|host| hosts.insert(host)), "twice: {line}");
        assert_eq!(site(home), (name.to_string(), home.to_string()), "its icon comes from the site itself");
    }
    assert!(names.len() > 30);
}
