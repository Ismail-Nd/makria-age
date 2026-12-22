# C1a — Two-device pilot on one computer

Branch `age/c1a-two-identity-pilot`, based on `age/a1-identity`. Linux container, PostgreSQL 16, Git LFS 3.8.1. 2026-12-22.

C1a is the part of C1 that one computer can test. The physical pilot still needs two computers.

## How it works

Each device is a separate process running AGE's real bridge and sync code, with its own session, home folder, Git settings and checkout. Both use a real Studio and a temporary bare Git remote through a local stand-in for GitHub's SSH service. Devices ignore the computer's own Git settings, and Git may use only the stand-in, so the pilot cannot reach a real remote. A disposable database schema and folder are removed at the end.

```sh
DATABASE_URL=postgres://… desktop/tests/two-device-pilot.sh
```

It takes under 15 seconds after building.

## Results

| Requirement | Observed |
|---|---|
| Two identities, one project | The invited member joined. Reusing the invitation and an outsider's access were refused. |
| Same commit and task state | Both checkouts and task lists matched after clone, push and a status change. |
| Dirty files survive | Edited, untracked and ignored files were untouched while sync paused, then sync resumed. |
| Divergence pauses sync | When both pushed at once, one won. The other kept its commit and paused until merged. |
| Protected branches | The push was refused and the commit kept. A separate review branch was accepted. |
| Git LFS | Large files arrived with full content. With a stored object missing, a commit that also edited and deleted ordinary files changed nothing. It arrived in full once the object returned. |
| Changed credentials | Revoked, read-only and stalled access failed without changes, then recovered. |
| Offline recovery | Offline commits were pushed on reconnection. Both devices stayed signed in through a Studio restart. |
| Sign-out | Signing out one device left the other signed in. |

## Actual failures recorded

- **Fixed:** a missing LFS object left other files half-updated and sync stuck. An independent review found this. AGE now downloads LFS files before changing the checkout.
- **Fixed:** a remote that never answered blocked every later sync. AGE now gives up on reaching it after 30 seconds.
- A change attempted while Studio is offline is refused and not saved for later. The member must repeat it.
- The first pilot run tried to reach github.com because this computer rewrites SSH addresses. Devices are now isolated from inherited Git settings.

## Known limits

- A connection that stalls during a large transfer, after answering, has no time limit.
- If someone changes files in the instant between AGE's last check and Git's update, Git's own protection applies.

## Needs two computers

- Separate hardware, operating systems, clocks and networks, including a real SSH tunnel.
- Real GitHub branch protection, credentials and LFS storage.
- The interface itself. The pilot drives the code beneath the window. `useGameSync` tests cover the controls.
- Germain's Windows build (B1).
