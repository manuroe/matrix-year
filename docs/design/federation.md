# Member lists, federation and spaces

Why `my` reads members and spaces the way it does. Definitions live in [stats_spec.md](../stats_spec.md) §11 and §12.

## Member lists: an own snapshot, kept current by the crawl

The federation stats (people and servers at the window start, each period end and today) need every joined room's member list.

- **Not `Room::members()`.** The SDK marks a room's members as unsynced whenever sliding sync returns it `limited`, so most rooms would refetch on every crawl. Loading the members of an encrypted room also makes the SDK track every member's devices: `/keys/query` traffic and crypto store growth for nothing `my` needs.
- **Not in sliding sync `required_state`.** Same data, but on every sync and for every room. That breaks the polite-client rule.
- **Not senders only.** It's free, but it counts only people who wrote. Senders are kept as "people who wrote".

So `my` keeps its own snapshot per room: the joined user IDs, valid at the room's latest event, stored encrypted in the room cache (`crawl::members`). It's read with one `GET /rooms/{id}/joined_members`, sent with `client.send`, outside the SDK's member and crypto handling. Servers answer `joined_members` from the room's current state, which is much faster on big rooms than `/members`, which loads every member event.

A later crawl reads the `m.room.member` events that pagination already returns and uses them to bring the snapshot up to date. A room with no new event needs nothing. The list is fetched again only when pagination did not read back to the snapshot's time: the window starts after it, or the room was skipped or failed.

Membership events read in and after the window rewind today's list to the window start and to each period end. A room that can't be rewound (its crawl stopped early, was skipped, or failed) counts with today's members at both ends, and the details say how many rooms that covers.

## Progress

Missing lists are read first, before messages, as one phase on the scan's progress bar. On a first scan every room needs its list anyway, so nothing is fetched twice. After the messages, a second, usually quick pass re-reads only the lists the crawl's events could not bring up to date. Reading every list up front would refetch lists the crawl updates for free.

## Spaces are not rooms

Matrix makes a space a room, but clients never show it as one. Spaces never count as rooms in reports: not in message counts, member counts or room totals.

Spaces are still read through `crawl_room` (`crawl::spaces`), but only for the account's own join time in each space. That is what "spaces joined this period" needs. The account's membership event can't give it, because a display-name change also updates that event. Space children come from `m.space.child` state; a child with an empty `via` is removed.

The tree on the Spaces card visits each space once and draws each room in the first space that reaches it. Levels deeper than 3 fold into their level-3 ancestor, so a few thousand rooms still fit on one card.
