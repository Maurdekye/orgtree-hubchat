# Hubchat 1.10.1

- **Fixed: a file could miss a hub.** When Hubchat couldn't read a file for a moment while sending it through several hubs, one hub never got its copy, and you weren't told. Hubchat now tries again, also after a restart. If the file still can't be read, **Message info** says that some of their devices may not get the message.
- **Fixed: Hubchat Web didn't always start** when you came back to it in the same tab from another page.
