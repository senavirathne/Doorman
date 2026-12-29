//! Lists that someone has written, or had an AI write.

use doorman::{LIST_FORMAT, OwnList, for_windows};

const ANSWER: &str = "\
Here is a block list for your Mac:

```text
# Name: Ads on my Mac

# Ads
doubleclick.net
*.ads.example.com  # banners
https://example.com/ads/*

# Unusual
/usr/local/bin/updater *
```

It leaves out `example.org`, because your mail needs it.
";

#[test]
fn an_answer_of_an_ai_becomes_a_list() {
    let list = OwnList::from(ANSWER);
    assert_eq!(list.name.as_ref().unwrap().to_string(), "Ads on my Mac");
    let lines: Vec<_> = list.lines().map(|line| (line.text.as_str(), line.comment.as_str())).collect();
    let expected =
        [("doubleclick.net", "Ads"), ("*.ads.example.com", "banners"), ("/usr/local/bin/updater *", "Unusual")];
    assert_eq!(lines, expected);
    let mistakes: Vec<_> = list.mistakes.iter().map(|(number, text, _)| (*number, text.as_str())).collect();
    assert_eq!(mistakes, [(9, "https://example.com/ads/*")], "by its line in the answer");
    let file = "\
# Name: Ads on my Mac

# Ads
doubleclick.net
*.ads.example.com  # banners

# Unusual
/usr/local/bin/updater *
";
    assert_eq!(list.to_string(), file);
    assert_eq!(OwnList::from(file).to_string(), file);
}

#[test]
fn a_list_needs_no_code_block() {
    let list = OwnList::from("example.com\r\n\r\nHello!\r\nexample.org\r\n");
    assert_eq!((&list.name, list.lines().count(), list.mistakes.len()), (&None, 2, 1));
    assert_eq!(list.to_string(), "example.com\n\nexample.org\n");
}

#[test]
fn lines_can_be_left_out() {
    let mut list = OwnList::from("example.com\n# mine\nexample.org\nexample.net\n");
    let second = list.lines().nth(1).unwrap().number;
    list.remove_line(second);
    assert_eq!(list.to_string(), "example.com\n# mine\nexample.net\n");
}

/// The description that the AI gets is a list itself.
#[test]
fn the_format_describes_itself() {
    for format in [LIST_FORMAT.clone(), for_windows(&LIST_FORMAT)] {
        let list = OwnList::from(format.as_str());
        assert!(list.mistakes.is_empty(), "{:?}", list.mistakes);
        assert_eq!((list.name.as_ref().unwrap().to_string().as_str(), list.lines().count()), ("Ads and trackers", 8));
    }
    let is_in_the_guide = include_str!("../docs/guide.md").contains(LIST_FORMAT.as_str());
    assert!(is_in_the_guide || cfg!(windows), "it shows the same example, for a Mac");
}
