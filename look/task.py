import importlib
import re

import tools

importlib.reload(tools)
t = tools.Tools(lab)
t.wake()


def mark(path, *places):
    """Lets the copy that gets built here say when it comes to these places."""
    text = Path(path).read_text()
    for name, before in places:
        assert text.count(before) == 1, (path, before)
        now = "std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() % 1_000_000"
        text = text.replace(before, f'eprintln!("{{}} {name}", {now});\n{before}')
    Path(path).write_text(text)


mark("src/firewall.rs",
     ("request", "        // A program could send its request and then turn into Doorman's app."),
     ("code sent", "        let mut repeated = String::new();"),
     ("code back", "        let is_same = sender.is_some()"),
     ("asked by", "        let user = user_of(client.get_ref())?;"),
     ("change", "        let step = request.step().map_err(NotChanged::Problem)?;"),
     ("scope", "        let log = self.log.lock().unwrap().size();"),
     ("question", "        let wait = self.one_approval_at_a_time.try_lock();"),
     ("approve", "        let (firewall, asked) = (self.clone(), question.clone());"))
mark("src/windows/approval.rs",
     ("session", "    let problem = |text: String| Err(NotChanged::Problem(text));"),
     ("dialog", "    let end = Instant::now() + ask.question.time_to_answer();"),
     ("dialog is open", "    dialog.send(&ask.question.encode())?;"))
t.build()
shell("git", "checkout", "-q", "src")
t.install()
t.run_with_log()
t.as_person("block C:\\Windows\\System32\\ping.exe")
t.follow("first", 30)
lab.key("esc")
time.sleep(3)
t.says()
lab.run("Get-Content C:\\trial\\doorman.txt -Tail 60; Get-Content C:\\Windows\\System32\\drivers\\etc\\hosts | Select-String -NotMatch '^#'", 30)
print("THE END")
