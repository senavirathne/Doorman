const main = document.querySelector("main")

// Each click loads the page again. This keeps the place in a profile's list.
const title = document.querySelector("h1")?.textContent
if (!location.hash) main.scrollTop = sessionStorage.getItem(title) ?? 0
addEventListener("pagehide", () => sessionStorage.setItem(title, main.scrollTop))

// The map says what is under the pointer.
const map = document.querySelector(".map")
if (map) addEventListener("pointermove", ({ target, clientX, clientY }) => {
    const label = target.closest(".map a")?.getAttribute("aria-label")
    const { left, top } = map.getBoundingClientRect()
    const tip = map.querySelector(".tip")
    tip.hidden = !label
    tip.textContent = label ?? ""
    tip.style.translate = `calc(${clientX - left}px - 50%) ${clientY - top}px`
})

// While a button is down, everything stays. WebKit drops a click if what is under the pointer has been replaced.
let isPressed = false
for (const name of ["pointerdown", "pointermove", "pointerup", "pointercancel"]) {
    addEventListener(name, ({ buttons }) => { isPressed = buttons > 0 })
}

// Shows another page without loading it, so that everything stays where it is.
let latest = 0
async function show(address) {
    const request = ++latest
    const text = await (await fetch(address)).text()
    if (request === latest && !isPressed) display(text)
}

// Shows what someone has clicked, however long that takes. The numbers go on counting meanwhile.
async function follow(address) {
    await loading(async () => {
        const text = await (await fetch(address)).text()
        latest++  // what the page has asked for before can be older
        display(text)
    })
}

// VoiceOver says what has become of a click, once. The page shows it next to what someone has clicked, or here.
const said = document.querySelector(".said")
let note = ""
function say(text) {
    if (text !== note) said.textContent = note = text
}
if (said.textContent) {  // VoiceOver only says what is new on a page
    const text = said.textContent
    say(" ")
    setTimeout(say, 100, text)
    setTimeout(() => said.classList.remove("shown"), 6000)
}

// Someone has to approve a change, and a long log can take seconds. The page says so, or people would click again.
async function loading(load) {
    let isOver = false
    const patience = setTimeout(async () => {
        // The app answers at once while macOS asks. While it is busy with something else, that can take a while.
        const asking = fetch("asking").then(answer => answer.text())
        const isAsking = await Promise.race([asking, new Promise(done => setTimeout(done, 200))]) === "yes"
        const live = document.body.dataset.live
        if (!isOver && isAsking && live) await show(live)
        if (isOver || isAsking && main.querySelector(".answer")) return
        say(isAsking ? "Waiting for macOS approval…" : "Loading…")
        said.classList.add("shown")
    }, 400)
    try {
        await load()
    } finally {
        isOver = true
        clearTimeout(patience)
        said.classList.remove("shown")
    }
}

// The next step of a click, such as an editor, gets the focus. Without it, that goes back to where it came from.
let opener
function display(text) {
    const page = new DOMParser().parseFromString(text, "text/html")
    const step = () => main.querySelector("[autofocus]")
    const preview = () => main.querySelector(".previewed .cancel")
    const [had, focused, wasPreview] = [step(), document.activeElement, preview()]
    if (page.body.dataset.mode !== document.body.dataset.mode) return location.replace("?")  // it has another design
    document.body.dataset.live = page.body.dataset.live ?? ""
    for (const part of document.querySelectorAll("nav, main")) update(part, page.querySelector(part.localName) ?? part)
    say(main.querySelector(".answer")?.dataset.said ?? "")
    // A list that applies at once shows what applies, also if a choice didn't work.
    for (const list of main.querySelectorAll(".at-once select")) list.value = list.querySelector("[selected]").value
    if (wasPreview && !preview()) main.querySelector(".previewed")?.reset()  // cancelled or done
    if (step() && step() !== had) {
        opener = focused.getAttribute("href")
        step().focus()
    } else if (had && !step()) main.querySelector(`a[href="${CSS.escape(opener)}"]`)?.focus()
    // Such as a list that has become a switch, because someone has decided
    else if (!focused.isConnected) main.querySelector(`[aria-label="${CSS.escape(focused.ariaLabel)}"]`)?.focus()
}

// The page follows what happens elsewhere while someone looks at it. A long log takes a while, so it gets more rest. But
// a busy Mac can take long for once, so that isn't for longer than 3 seconds.
let restUntil = 0
function rest() {  // time to read what a click has done, or why it hasn't
    if (main.querySelector("[role=alert], [role=status]")) restUntil = performance.now() + 8000
}
async function count() {
    const start = performance.now()
    try {
        const live = document.body.dataset.live
        if (!document.hidden && start > restUntil && live) await show(live)
    } finally {  // also without an answer
        const time = performance.now() - start
        setTimeout(count, Math.min(Math.max(1000, 10 * time), 3000))
    }
}
rest()
setTimeout(count, 1000)

// The other mode has another design. It can change in the menu, or by a command.
if (document.body.dataset.mode) setInterval(async () => {
    if (document.hidden) return
    const mode = await (await fetch("mode")).text()
    if (mode !== document.body.dataset.mode) location.replace("?")
}, 1000)

// In the menu and in the simple mode, a click changes one thing, and everything else stays as it is.
if (main.matches(".menu, .simple")) {
    // Someone has to approve most changes, which can take a while. So one comes after the other, and none twice.
    const waiting = new Set()
    let turn = Promise.resolve()
    const change = address => {
        if (waiting.has(address)) return
        waiting.add(address)
        turn = turn.then(async () => {
            say("")
            await follow(address)
            rest()
        }).catch(console.error).finally(() => waiting.delete(address))
    }
    addEventListener("click", event => {
        if (!event.target.closest(".profile summary")) main.querySelector(".profile")?.removeAttribute("open")
        const link = event.target.closest("a")
        if (!link) return
        event.preventDefault()
        const address = link.getAttribute("href")
        // Some pages stand on their own, because nothing else changes them.
        const isAlone = /^\?(why|warning|about)/.test(address) || !document.body.dataset.live
        if (address.startsWith("?") && isAlone) return leave(address)
        if (address.startsWith("?")) return change(address)
        // The app does what the others say: it opens its window, or gives the menu one of its own.
        if (link.ariaPressed) link.ariaPressed = link.ariaPressed === "false"
        fetch(address)
    })
    addEventListener("submit", event => {
        event.preventDefault()
        change("?" + new URLSearchParams(new FormData(event.target)))
    })
}

// A link to the web opens in the browser, and everything here stays.
else main.addEventListener("click", event => {
    const link = event.target.closest("a[href^='web?']")
    if (!link) return
    event.preventDefault()
    fetch(link.getAttribute("href"))
})

// As in Finder, opening an entry leaves the others where they are, and sorting leaves the open groups open. People
// double-click there, but one click is enough here.
main.addEventListener("click", async event => {
    const link = event.target.closest(":is(.columns-view li, .icons-view, .path, .connections thead) a")
    if (!link) return
    event.preventDefault()
    if (event.detail > 1) return
    link.focus()
    await follow(link.getAttribute("href"))
    const columns = main.querySelector(".columns-view")
    if (columns) columns.scrollLeft = columns.scrollWidth
})

// So do the keys: arrows in the columns, and with the command key 1 to 4 for the views and F for the search. Windows has the
// control key for that.
const isCommand = navigator.platform.startsWith("Mac") ? event => event.metaKey : event => event.ctrlKey && !event.altKey
addEventListener("keydown", event => {
    const entry = document.activeElement.closest(".column li")
    const column = entry?.parentElement
    const next = isCommand(event) ? main.querySelectorAll(".views a")[event.key - 1] : {
        ArrowDown: entry?.nextElementSibling?.firstElementChild,
        ArrowUp: entry?.previousElementSibling?.firstElementChild,
        ArrowRight: column?.nextElementSibling?.querySelector("li a"),
        ArrowLeft: column?.previousElementSibling?.querySelector("[aria-current]"),
    }[event.key]
    const search = isCommand(event) && event.key === "f" && main.querySelector(".search input[type=search]")
    if (event.key === "Escape") {
        const cancel = main.querySelector(".cancel")
        if (cancel) cancel.click()
        else if (main.matches(".menu")) fetch("close")
    }
    if (!next && !search) return
    event.preventDefault()
    if (search) return search.select()
    next.focus()
    next.click()
})

// What someone types to find something applies at once, and everything is there again as soon as the field is empty.
const isForFinding = field => field.matches("input[type=search], .at-once input[type=number]")
let typing
function find(form) {
    clearTimeout(typing)
    follow("?" + new URLSearchParams(new FormData(form)))
}
main.addEventListener("input", ({ target }) => {
    if (!isForFinding(target)) return
    clearTimeout(typing)
    typing = setTimeout(find, target.value ? 200 : 0, target.form)
})
main.addEventListener("submit", event => {
    if (![...event.target.elements].some(isForFinding)) return
    event.preventDefault()
    find(event.target)
})

// What a form would do stands in it, and follows each change. Nothing happens until someone sends the form.
main.addEventListener("change", ({ target }) => {
    if (target.form?.matches(".previewed")) follow("?" + new URLSearchParams(new FormData(target.form)) + "&preview")
})

// So does what someone chooses from a list without a button, or a date. While they type a year, it isn't in the range yet.
main.addEventListener("change", ({ target }) => {
    if (target.matches(".at-once select, .at-once input[type=date]") && target.form.checkValidity()) target.form.requestSubmit()
})

// What nobody has taken care of leads to a page that takes the place of this one, once it is there.
function leave(address) {
    loading(() => new Promise(() => {}))
    if (address) location.assign(address)
}
addEventListener("click", event => {
    if (event.defaultPrevented || !event.target.closest("a[href^='?']")) return
    if (event.detail > 1) event.preventDefault()  // people double-click, and macOS would ask twice
    else leave()
})
addEventListener("submit", event => { if (!event.defaultPrevented) leave() })

// With the keyboard, someone goes on where they were, also on the page that follows. An explanation leads back to a page as
// it was: what was open there, and the link that someone has clicked.
const nameOf = element => element.ariaLabel ?? element.textContent
const focusOn = name => {
    const wanted = [...document.querySelectorAll("a, select")].find(element => nameOf(element) === name)
    wanted?.focus({ preventScroll: true })
}
const keyOf = details => details.closest("[data-key]")?.dataset.key
addEventListener("click", ({ target, detail }) => {
    const link = target.closest("a[href^='?']")
    if (!link) return
    if (!detail) sessionStorage.setItem("focus", nameOf(link))
    const back = new URLSearchParams(link.getAttribute("href")).get("back")
    if (!back || document.querySelector("h1")?.textContent.startsWith("Why")) return
    const open = [...main.querySelectorAll("details[open]")].map(keyOf)
    sessionStorage.setItem("place", JSON.stringify({ back, open, top: main.scrollTop, name: nameOf(link) }))
}, true)
if (document.activeElement === document.body) focusOn(sessionStorage.getItem("focus"))
sessionStorage.removeItem("focus")
const place = JSON.parse(sessionStorage.getItem("place"))
if (place?.back === (location.search || "?")) {
    sessionStorage.removeItem("place")
    for (const details of main.querySelectorAll("details")) if (place.open.includes(keyOf(details))) details.open = true
    main.scrollTop = place.top
    focusOn(place.name)
}

// Space presses a switch or a choice, and the arrows go from one choice to the next, as with native ones.
addEventListener("keydown", event => {
    const control = document.activeElement
    if (event.key === " " && control.matches("a[role]")) {
        event.preventDefault()
        control.click()
    }
    const step = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[event.key]
    if (!step || !control.matches("a[role=radio]")) return
    event.preventDefault()
    const choices = [...control.closest("[role=radiogroup]").querySelectorAll("[role=radio]")]
    choices.at((choices.indexOf(control) + step) % choices.length).focus()
})

// Changes only what differs. A click or what someone types would get lost with an element that is replaced.
function update(old, wanted) {
    if (old.isEqualNode(wanted) || old.className === "tip") return  // the pointer decides what the tip says
    if (old.nodeName !== wanted.nodeName || !old.attributes) return old.replaceWith(wanted)  // texts have none
    const isNew = old.getAttribute("value") !== wanted.getAttribute("value")
    if (isNew && old !== document.activeElement) old.value = wanted.value  // instead of what someone typed before
    const chosen = old.localName === "select" && old.value
    const isMine = ({ name }) => name !== "open"  // whoever looks at it opens and closes it
    for (const { name } of [...old.attributes].filter(isMine)) if (!wanted.hasAttribute(name)) old.removeAttribute(name)
    for (const { name, value } of [...wanted.attributes].filter(isMine)) old.setAttribute(name, value)
    if ("list" in wanted.dataset) return updateList(old, wanted)
    updateParts(old, [...wanted.childNodes])
    if (chosen) old.value = chosen  // its place can be another one now
}

// What tells an element from those next to it. Its first class says what it is, and others how it looks right now.
function kind(node) {
    if (!node.attributes) return node.nodeName
    const fields = node.localName === "form" ? Array.from(node.elements, field => field.name) : []
    const heading = /^h[1-6]$/.test(node.localName) ? node.textContent : ""
    return [node.localName, node.id, node.classList[0], ...fields, heading].join("|")
}

// What someone sees stays the same element, even if something new has come before it, or something is gone.
function updateParts(old, parts) {
    const kinds = parts.map(kind)
    let present = old.firstChild
    const next = () => { const part = present; present = part.nextSibling; return part }
    parts.forEach((part, index) => {
        while (present && !kinds.includes(kind(present), index)) next().remove()
        if (present && kind(present) === kinds[index]) update(next(), part)
        else old.insertBefore(part, present)
    })
    while (present) next().remove()
}

// Entries stay where they are while someone looks, so that nothing moves under the pointer. In a sorted list, that is
// while someone points at it.
function updateList(old, wanted) {
    const present = new Map([...old.children].map(entry => [entry.dataset.key, entry]))
    const entries = [...wanted.children].map(entry => {
        const same = present.get(entry.dataset.key)
        present.delete(entry.dataset.key)
        if (same) update(same, entry)
        return same ?? entry
    })
    present.forEach(entry => entry.remove())
    if (entries.every((entry, index) => entry === old.children[index])) return
    const canMove = wanted.dataset.list === "sorted" && !old.matches(":hover")
    const focused = document.activeElement  // an entry loses the focus when it moves
    old.append(...canMove ? entries : entries.filter(entry => entry.parentNode !== old))
    focused.focus({ preventScroll: true })
}
