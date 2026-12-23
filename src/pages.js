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

// Shows another page without loading it, so that everything stays where it is.
async function show(address) {
    const text = await (await fetch(address)).text()
    update(main, new DOMParser().parseFromString(text, "text/html").querySelector("main"))
}

// The numbers go on counting while someone looks at them. A long log takes a while, so it gets more rest.
async function count() {
    const start = performance.now()
    if (!document.hidden) await show(location)
    setTimeout(count, Math.max(1000, 10 * (performance.now() - start)))
}
if ("live" in main.dataset) setTimeout(count, 1000)

// In the menu, a click changes one thing, and everything else stays as it is.
if (main.matches(".menu")) {
    addEventListener("click", event => {
        if (!event.target.closest(".profile summary")) main.querySelector(".profile")?.removeAttribute("open")
        const address = event.target.closest("a")?.getAttribute("href")
        if (!address?.startsWith("?")) return
        event.preventDefault()
        show(address)
    })
    addEventListener("submit", event => {
        event.preventDefault()
        show("?" + new URLSearchParams(new FormData(event.target)))
    })
}

// A form without a button applies once someone leaves one of its fields.
main.addEventListener("change", ({ target }) => { if (target.form?.matches(".at-once")) target.form.submit() })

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
    const canMove = wanted.dataset.list === "sorted" && !old.matches(":hover")
    old.append(...canMove ? entries : entries.filter(entry => entry.parentNode !== old))
}
