# Screen inventory — production-promotion

## SCR-01 — Release approval

- **Entry:** From the task deployment timeline for a production target.
- **States:** No verified candidate; ready for review; rejected; confirmed; stale; applying; observed success; failed or inconclusive.
- **Evidence:** Project, environment, source SHA, exact image digest, staging evidence link, approval actor/time, target revision, desired commit and current live outcome. Long identifiers have accessible full text.
- **Actions:** Authorized owners can approve or reject with an optional cause; metadata stays read-only for observers. A decision targets a server-confirmed immutable candidate. A stale selection prompts refresh before a new decision.
- **Accessibility:** Preserve keyboard focus after decision, expose error and status text to assistive technology, and provide compact wrapping on mobile.
