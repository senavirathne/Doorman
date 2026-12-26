//! The addresses that the videos of streaming sites come from, and what people change about them.

use std::fs;
use std::path::PathBuf;

use doorman::{
    HeavyAddress, Host, SiteName, StreamingAddress, StreamingSites, heavy_addresses, typed_address, typed_site,
};

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("doorman-streaming-{name}-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    fn sites(&self) -> StreamingSites {
        StreamingSites::new(self.0.join("doorman.rules"))
    }

    fn file(&self) -> String {
        fs::read_to_string(self.0.join("doorman.streaming-sites")).unwrap()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn site_of(sites: &[StreamingAddress], host: &str) -> Option<String> {
    let host = host.parse().unwrap();
    let address = sites.iter().find(|address| address.is_on && address.host.has(&host));
    address.map(|address| address.site.to_string())
}

fn site(name: &str) -> SiteName {
    name.parse().unwrap()
}

fn host(text: &str) -> Host {
    text.parse().unwrap()
}

/// The videos, but not the pages, so that those stay fast.
#[test]
fn knows_where_the_videos_of_many_sites_come_from() {
    let sites = Folder::new("known").sites().list().unwrap();
    for (host, site) in [
        ("rr3---sn-npoe7ns6.googlevideo.com", "YouTube"),
        ("video.fcmb1-2.fna.fbcdn.net", "Facebook"),
        ("scontent-sin6-1.cdninstagram.com", "Instagram"),
        ("instagram.fcmb1-2.fna.fbcdn.net", "Instagram"),
        ("v16-webapp-prime.us.tiktok.com", "TikTok"),
        ("v19.tiktokcdn-us.com", "TikTok"),
        ("pull-hls-f16-sg01.tiktokcdn.com", "TikTok"),
        ("video.twimg.com", "X"),
        ("ipv4-c001-cmb001-ix.1.oca.nflxvideo.net", "Netflix"),
        ("s3-iad-ww.cf.videorolls.row.aiv-cdn.net", "Prime Video"),
        ("vod-akc-ap-south-1.media.dssott.com", "Disney+"),
        ("hses3.hotstar.com", "Hotstar"),
        ("video-weaver.fra02.hls.ttvnw.net", "Twitch"),
        ("vod-progressive.vimeocdn.com", "Vimeo"),
        ("166vod-adaptive.akamaized.net", "Vimeo"),
        ("v.redd.it", "Reddit"),
        ("v1.pinimg.com", "Pinterest"),
    ] {
        assert_eq!(site_of(&sites, host).as_deref(), Some(site), "{host}");
    }
    for host in [
        "www.youtube.com",
        "i.ytimg.com",
        "static.xx.fbcdn.net",
        "www.tiktok.com",
        "p16-sign.tiktokcdn.com",
        "pbs.twimg.com",
        "www.netflix.com",
        "www.primevideo.com",
        "www.disneyplus.com",
        "www.apple.com",
        "i.redd.it",
        "i.pinimg.com",
    ] {
        assert_eq!(site_of(&sites, host), None, "{host}");
    }
}

/// The file has only what differs from Doorman's own list, so that list can go on growing.
#[test]
fn people_can_change_the_addresses() {
    let folder = Folder::new("changes");
    let sites = folder.sites();
    let site_of = |host: &str| site_of(&sites.list().unwrap(), host);
    let scontent = "scontent.fcmb1-2.fna.fbcdn.net";
    sites.add(&site("facebook"), Some(&host("scontent*.fbcdn.net"))).unwrap();
    sites.add(&site("Peo TV"), Some(&host("*.peotv.example"))).unwrap();
    sites.add(&site("Peo TV"), Some(&host("*.peotv.example"))).unwrap();
    assert_eq!(folder.file(), "scontent*.fbcdn.net Facebook\n*.peotv.example Peo TV\n");
    assert_eq!((site_of(scontent), site_of("live.peotv.example")), (Some("Facebook".into()), Some("Peo TV".into())));

    assert!(sites.remove(&site("YouTube"), None).unwrap() && !sites.remove(&site("YouTube"), None).unwrap());
    assert!(sites.remove(&site("Peo TV"), None).unwrap());
    let instagram = host("*.cdninstagram.com");
    assert!(sites.remove(&site("Instagram"), Some(&instagram)).unwrap());
    assert_eq!(
        folder.file(),
        "scontent*.fbcdn.net Facebook\n# *.peotv.example Peo TV\n# *.googlevideo.com YouTube\n\
         # *.cdninstagram.com Instagram\n"
    );
    assert_eq!((site_of("rr1.googlevideo.com"), site_of("live.peotv.example")), (None, None));
    assert_eq!(site_of("instagram.fcmb1-2.fna.fbcdn.net").as_deref(), Some("Instagram"), "it still has the other one");

    sites.add(&site("YouTube"), None).unwrap();
    sites.add(&site("Peo TV"), None).unwrap();
    assert_eq!(site_of("live.peotv.example").as_deref(), Some("Peo TV"));
    assert!(sites.delete(&site("Peo TV"), &host("*.peotv.example")).unwrap());
    assert!(!sites.delete(&site("Netflix"), &host("*.nflxvideo.net")).unwrap(), "that is Doorman's own");
    assert_eq!(folder.file(), "scontent*.fbcdn.net Facebook\n# *.cdninstagram.com Instagram\n");
    let error = sites.add(&site("Nowhere"), None).unwrap_err();
    assert_eq!(error.to_string(), "there is no streaming site Nowhere, so name one of its addresses too");
    sites.reset().unwrap();
    assert_eq!(folder.file(), "");
    fs::write(folder.0.join("doorman.streaming-sites"), "# mine\n\nnonsense\n").unwrap();
    assert!(sites.list().unwrap_err().to_string().ends_with(": “nonsense” isn’t an address and the name of its site"));
}

/// People copy it from anywhere, such as from the browser.
#[test]
fn an_address_can_be_written_in_many_ways() {
    for (text, expected) in [
        ("https://v16.tiktokcdn.com/abc/video.mp4?x=1", "*.v16.tiktokcdn.com"),
        ("videos.example.com", "*.videos.example.com"),
        ("https://www.example.com/video?x=1", "*.example.com"),
        ("www.example.com/share?of=https://other.example/", "*.example.com"),
        ("www.gov.uk", "*.www.gov.uk"), // everything below gov.uk would be other sites
        ("*.www.example.com", "*.www.example.com"),
        (" *.Example.com ", "*.example.com"),
        ("video*.example.com:443", "video*.example.com"),
        ("203.0.113.7", "203.0.113.7"),
        ("203.0.113.*", "203.0.113.0/24"),
    ] {
        assert_eq!(typed_address(text).unwrap().to_string(), expected, "{text}");
    }
    for wrong in ["", "*", "com", "*.com", "two words", "localhost", "https://", "site:facebook.com", "0.0.0.0/0"] {
        assert!(typed_address(wrong).is_err(), "{wrong:?}");
    }
    assert!(
        "# mine".parse::<SiteName>().is_err() && "".parse::<SiteName>().is_err() && "a\nb".parse::<SiteName>().is_err()
    );
}

/// People know a site by its name or its address, and mean all of it. So it's the same as when they click “All of …”.
#[test]
fn reads_a_site_as_people_type_it() {
    for (typed, expected) in [
        ("YouTube", "site:youtube.com"),
        ("youtube", "site:youtube.com"),
        ("https://www.youtube.com/watch?v=1", "site:youtube.com"),
        ("m.facebook.com", "site:facebook.com"),
        ("site:facebook.com", "site:facebook.com"),
        ("static.xx.fbcdn.net", "*.static.xx.fbcdn.net"),
        ("*.facebook.com", "*.facebook.com"),
        ("example.com", "site:example.com"),
        ("www.example.com", "site:example.com"),
        (" HTTPS://www.Example.com/a?b=1#c ", "site:example.com"),
        ("site:example.com", "site:example.com"),
        ("*.example.com", "*.example.com"),
        ("https://www.gov.uk/browse", "site:www.gov.uk"),
        ("https://video.example.com/a", "*.video.example.com"),
        ("203.0.113.7", "203.0.113.7"),
    ] {
        assert_eq!(typed_site(typed).unwrap().to_string(), expected, "{typed}");
    }
    for wrong in ["", "*", "two words", "com", "https://"] {
        assert!(typed_site(wrong).is_err(), "{wrong:?}");
    }
}

/// The servers of a site have numbers, and another one can answer the next time.
#[test]
fn finds_what_uses_a_lot_and_is_missing_on_the_list() {
    let sites = Folder::new("heavy").sites().list().unwrap();
    let used = [
        ("rr3---sn-npoe7ns6.googlevideo.com", 200_000_000),
        ("scontent.fcmb1-2.fna.fbcdn.net", 40_000_000),
        ("scontent-sin6-1.xx.fbcdn.net", 30_000_000),
        ("media-sin6-1.cdn.whatsapp.net", 60_000_000),
        ("d2nvs31859zcd8.cloudfront.net", 20_000_000),
        ("dms.licdn.com", 15_000_000),
        ("www.example.com", 1_000_000),
    ];
    let used = used.map(|(host, bytes)| (host.parse().unwrap(), bytes));
    let expected = [
        ("Facebook", "scontent*.fbcdn.net", 70_000_000, true),
        ("WhatsApp", "media*.whatsapp.net", 60_000_000, false),
        ("d2nvs31859zcd8.cloudfront.net", "*.d2nvs31859zcd8.cloudfront.net", 20_000_000, false),
        ("LinkedIn", "*.dms.licdn.com", 15_000_000, false),
    ];
    let expected = expected.map(|(site, host, bytes, is_streaming)| HeavyAddress {
        site: site.parse().unwrap(),
        host: host.parse().unwrap(),
        bytes,
        is_streaming,
    });
    assert_eq!(heavy_addresses(&sites, used), expected);
}

/// Most of what uses a lot isn't a video.
#[test]
fn knows_a_streaming_site_by_its_name() {
    let sites = Folder::new("by-name").sites().list().unwrap();
    let is_streaming = |host: &str| heavy_addresses(&sites, [(host.parse().unwrap(), 50_000_000)])[0].is_streaming;
    for host in [
        "www.facebook.com", // it's on the list with other addresses
        "video-edge-7.example.net",
        "livestream.example.org",
        "hls-3.cdn.example.net",
        "vod12.example.com",
        "cdn.peotv.example",
    ] {
        assert!(is_streaming(host), "{host}");
    }
    for host in [
        "media-sin6-1.cdn.whatsapp.net",
        "audio-fa.scdn.co",
        "swcdn.apple.com",
        "content.dropboxapi.com",
        "outlook.live.com",
        "d2nvs31859zcd8.cloudfront.net",
    ] {
        assert!(!is_streaming(host), "{host}");
    }
}
