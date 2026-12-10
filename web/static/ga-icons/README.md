# Game icons

The client's own artwork, used for the class and device icons on the PvP
reports: `classes/` is the four agent classes, `device-icons/<device_id>.png`
the gear the server records stats for (the same ids `ga_match_device_stats`
and `asm_data_set_items` use).

Both sets came from the GA cards registry (Jeronix) while its site was being
retired, so the reports here keep the icons its players are used to. They are
the game's UI art, not artwork drawn for this site — the project's licence
covers the code, not the client's assets (see `NOTICE`).

Missing art is not an error: every icon is decoration beside a written name,
and the components drop the image when a file is absent, so a device the
server adds tomorrow shows its name and nothing breaks.
