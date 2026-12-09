"""A real sign-in and sign-out against the stack's Keycloak, as the seeded member1. Called by tests/stack.sh.

Usage: signin.py <app url>. Cookies are kept by hand: both servers set Secure cookies on plain-HTTP localhost,
which browsers accept there and Python's cookie jar does not send back.
"""
import html, http.client, json, re, sys
from urllib.parse import urlencode, urlsplit

APP = sys.argv[1]
REALM = "http://keycloak.localhost:8081/realms/test"
jars = {}


def send(url, form=None):
    """One request, no redirect followed: (status, location, body)."""
    parts = urlsplit(url)
    jar = jars.setdefault(parts.netloc, {})
    connection = http.client.HTTPConnection("127.0.0.1", parts.port, timeout=20)
    headers = {"Host": parts.netloc, "Cookie": "; ".join(f"{k}={v}" for k, v in jar.items())}
    if form is not None:
        headers["Content-Type"] = "application/x-www-form-urlencoded"
    path = parts.path + (f"?{parts.query}" if parts.query else "")
    connection.request("GET" if form is None else "POST", path, urlencode(form) if form else None, headers)
    response = connection.getresponse()
    for name, value in response.getheaders():
        if name.lower() == "set-cookie":
            key, _, rest = value.partition("=")
            jar[key] = rest.split(";")[0]
    body = response.read().decode()
    connection.close()
    return response.status, response.getheader("Location"), body


def check(name, got, want):
    if got != want:
        sys.exit(f"FAIL {name}: got {got!r}, want {want!r}")
    print(f"PASS {name}")


users = json.load(open("deploy/dev/keycloak/realm-test.json"))["users"]
password = next(u["credentials"][0]["value"] for u in users if u["username"] == "member1")

_, start, _ = send(f"{APP}/auth/login?return=/alpha/wiki")
_, provider, _ = send(start)
_, _, page = send(provider)
action = html.unescape(re.search(r'<form[^>]*id="kc-form-login"[^>]*action="([^"]+)"', page).group(1))
_, back, _ = send(action, {"username": "member1", "password": password})
check("sign-in returns to the callback under the base", (back or "").split("?")[0], f"{APP}/login/oauth2/code/oidc")
check("the callback goes where sign-in started", send(back)[1], f"{APP}/alpha/wiki")
status, _, body = send(f"{APP}/api/v1/me")
me = json.loads(body)
check("signed in as the seeded user", (status, me["handle"], me["id"]),
      (200, "member1", "10000000-0000-4000-8000-0000000000a3"))
out = send(f"{APP}/auth/logout", {"_csrf": me["csrfToken"]})[1] or ""
check("sign-out goes to the provider", out.split("?")[0], f"{REALM}/protocol/openid-connect/logout")
check("the provider sends the browser back", send(out)[1], f"{APP}/")
check("signed out", send(f"{APP}/api/v1/me")[0], 401)
