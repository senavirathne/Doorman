// Each click loads the page again. This keeps the place in a profile's list.
const main = document.querySelector("main")
const profile = document.querySelector("h1")?.textContent
main.scrollTop = sessionStorage.getItem(profile) ?? 0
addEventListener("pagehide", () => sessionStorage.setItem(profile, main.scrollTop))
