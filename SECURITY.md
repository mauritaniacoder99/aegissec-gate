# Security policy

AegisSec Gate is an experimental local research project. Include the exact
commit and affected platform in a report. No production support window or
response time is promised.

## Report a concern privately

On this repository's **Security** tab, open **Advisories** and use
**Report a vulnerability** when the button is available.
[GitHub's reporting guide](https://docs.github.com/en/code-security/how-tos/report-and-fix-vulnerabilities/report-privately)
describes the private submission process.

If that channel is unavailable, ask the maintainer to enable private reporting.
A public request should contain only the request for a contact channel. Wait
for a private channel before sharing technical details.

Please include the expected and observed behavior, the relevant trust boundary,
and a minimal reproduction using invented data. Keep private reports, tokens,
real tool inputs, user data and raw operator logs out of issues and pull requests.

## Scope

The [trust model](docs/threat-model.md) describes the boundary of the local
guard. Report unexpected behavior in policy decisions, containment ordering,
state recovery or evidence verification. Report third-party issues privately
to the maintainers of the affected component.
