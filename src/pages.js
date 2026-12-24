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
    const text = await (await fetch(address)).text()
    latest++  // what the page has asked for before can be older
    display(text)
}

function display(text) {
    const page = new DOMParser().parseFromString(text, "text/html")
    if (page.body.dataset.mode !== document.body.dataset.mode) return location.replace("?")  // it has another design
    update(main, page.querySelector("main"))
    // A list shows what applies, also if a choice didn't work.
    for (const list of main.querySelectorAll("select")) list.value = list.querySelector("[selected]").value
}

// The numbers go on counting while someone looks at them. A long log takes a while, so it gets more rest.
let restUntil = 0
async function count() {
    const start = performance.now()
    if (!document.hidden && start > restUntil) await show(main.dataset.live)
    setTimeout(count, Math.max(1000, 10 * (performance.now() - start)))
}
if (main.dataset.live) setTimeout(count, 1000)

// The other mode has another design. It can change in the menu, or by a command.
if (document.body.dataset.mode) setInterval(async () => {
    if (document.hidden) return
    const mode = await (await fetch("mode")).text()
    if (mode !== document.body.dataset.mode) location.replace("?")
}, 1000)

// In the menu and in the simple mode, a click changes one thing, and everything else stays as it is.
if (main.matches(".menu, .simple")) {
    const change = async address => {
        await follow(address)  // this can take a while, because someone has to approve it
        if (main.querySelector("[role=alert]")) restUntil = performance.now() + 8000  // time to read what went wrong
    }
    addEventListener("click", event => {
        if (!event.target.closest(".profile summary")) main.querySelector(".profile")?.removeAttribute("open")
        const link = event.target.closest("a")
        if (!link) return
        event.preventDefault()
        const address = link.getAttribute("href")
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

// As in Finder, opening an entry leaves the others where they are. People double-click there, but one click is enough here.
main.addEventListener("click", async event => {
    const link = event.target.closest(":is(.columns-view li, .icons-view, .path) a")
    if (!link) return
    event.preventDefault()
    if (event.detail > 1) return
    link.focus()
    await follow(link.getAttribute("href"))
    const columns = main.querySelector(".columns-view")
    if (columns) columns.scrollLeft = columns.scrollWidth
})

// So do the keys: arrows in the columns, and with the command key 1 to 4 for the views and F for the search.
addEventListener("keydown", event => {
    const entry = document.activeElement.closest(".column li")
    const column = entry?.parentElement
    const next = event.metaKey ? main.querySelectorAll(".views a")[event.key - 1] : {
        ArrowDown: entry?.nextElementSibling?.firstElementChild,
        ArrowUp: entry?.previousElementSibling?.firstElementChild,
        ArrowRight: column?.nextElementSibling?.querySelector("li a"),
        ArrowLeft: column?.previousElementSibling?.querySelector("[aria-current]"),
    }[event.key]
    const search = event.metaKey && event.key === "f" && main.querySelector(".search input[type=search]")
    if (!next && !search) return
    event.preventDefault()
    if (search) return search.select()
    next.focus()
    next.click()
})

// A form without a button applies once someone chooses something, or leaves one of its fields.
main.addEventListener("change", ({ target }) => { if (target.form?.matches(".at-once")) target.form.requestSubmit() })

// Changes only what differs. A click or what someone types would get lost with an element that is replaced.
function update(old, wanted) {
    if (old.isEqualNode(wanted)) return
    if (old.nodeName !== wanted.nodeName || !old.attributes) return old.replaceWith(wanted)  // texts have none
    if (old.getAttribute("value") !== wanted.getAttribute("value")) old.value = wanted.value  // instead of what someone typed
    const isMine = ({ name }) => name !== "open"  // whoever looks at it opens and closes it
    for (const { name } of [...old.attributes].filter(isMine)) if (!wanted.hasAttribute(name)) old.removeAttribute(name)
    for (const { name, value } of [...wanted.attributes].filter(isMine)) old.setAttribute(name, value)
    if ("list" in wanted.dataset) return updateList(old, wanted)
    const parts = [...wanted.childNodes]
    while (old.childNodes.length > parts.length) old.lastChild.remove()
    parts.forEach((part, index) => {
        const present = old.childNodes[index]
        if (present) update(present, part)
        else old.append(part)
    })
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
