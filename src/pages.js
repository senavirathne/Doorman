const main = document.querySelector("main")

// Each click loads the page again. This keeps the place in a profile's list.
const title = document.querySelector("h1")?.textContent
if (!location.hash) main.scrollTop = sessionStorage.getItem(title) ?? 0
addEventListener("pagehide", () => sessionStorage.setItem(title, main.scrollTop))

// The numbers go on counting while someone looks at them.
if ("live" in main.dataset) setInterval(async () => {
    if (document.hidden) return
    const text = await (await fetch(location)).text()
    update(main, new DOMParser().parseFromString(text, "text/html").querySelector("main"))
}, 1000)

// Changes only what differs. A click or the focus would get lost with an element that is replaced.
function update(old, wanted) {
    if (old.isEqualNode(wanted)) return
    if (old.nodeName !== wanted.nodeName || !old.firstChild || !wanted.firstChild) return old.replaceWith(wanted)
    for (const { name, value } of wanted.attributes) old.setAttribute(name, value)
    const parts = [...wanted.childNodes]
    while (old.childNodes.length > parts.length) old.lastChild.remove()
    parts.forEach((part, index) => {
        const present = old.childNodes[index]
        if (present) update(present, part)
        else old.append(part)
    })
}
