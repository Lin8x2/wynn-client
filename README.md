# Wynn Client

**An all-in-one, feature-rich community launcher and custom client experience built with Tauri (Rust) for players joining Wynncraft (`play.wynncraft.com`).**

> **Disclaimer & Non-Affiliation Notice**  
> **Wynn Client** is an independent, open-source community project created by **LinRay**. It is **not** an official product of, nor is it affiliated with, endorsed by, or associated with **Mojang Studios**, **Microsoft**, or **Wynncraft**.  
> All visual branding, UI layouts, and icons in this project are original creations and do not use official Mojang or Wynncraft trademarks.

---

## Overview

New and non-English-speaking players often face steep onboarding barriers when starting Wynncraft—from configuring Java runtimes and Fabric mods to navigating English-only quests, complex combat stats, and buried audio/keybind settings.

**Wynn Client** bridges this gap by combining a modern **Tauri (Rust)** desktop launcher with a cohesive **Fabric 1.21.11** client-side UX suite, delivering an intuitive, localized, and high-performance RPG experience while strictly adhering to Mojang's authentication guidelines and Wynncraft's server rules.

## Key Features

* **Official Microsoft Authentication:** Authenticates users exclusively via the official Microsoft OAuth 2.0 Authorization Code flow (with PKCE) through Xbox Live and Minecraft Services.
* **Hardware-Aware Performance Tiering:** Automatically detects system RAM and dedicated GPU VRAM to recommend balanced **Low**, **Medium**, or **High** performance presets (configuring Sodium, Lithium, FerriteCore, ImmediatelyFast, EntityCulling, and optional Iris Shaders).
* **Automated Runtime & Mod Provisioning:** Automatically provisions an isolated **Java 21** runtime (via the official Adoptium API) and **Fabric Loader 1.21.11**, dynamically fetching required open-source mods from the **Modrinth CDN** with SHA-512 integrity verification.
* **Custom In-Game Client UX Suite:**
  * Direct connection to `play.wynncraft.com` via Minecraft's native Quick Play argument (`--quickPlayMultiplayer`).
  * Custom client-side localization overlay for NPC dialogues, item tooltips, and UI elements.
  * Transparent full-screen ESC dashboard featuring real-time combat stats, party/social shortcuts, an interactive visual keybind mapper, and an integrated audio mixer.
  * Seamless compatibility with community-standard mods such as **Wynntils** and **Voices of Wynn**.

## Security, Privacy & Compliance

1. **Online-Mode Accounts Only:** Offline, cracked, or unauthenticated accounts are strictly unsupported. A valid Minecraft: Java Edition license is required.
2. **Zero Credential Collection:** Wynn Client never handles, views, or stores user passwords. Login occurs directly through Microsoft's official authentication portal, and OAuth refresh tokens are encrypted locally via the operating system's native credential store (**Windows Credential Manager / DPAPI**).
3. **No Redistribution of Copyrighted Assets:** This repository and its releases do **not** bundle or redistribute Mojang game binaries, CurseForge files, or third-party `.jar` mods. All third-party components are downloaded directly from official Mojang, Adoptium, and Modrinth endpoints at runtime.
4. **Wynncraft Server Rule Compliance:** Despite the "Client" naming style, all custom Fabric enhancements in this ecosystem are strictly **client-side visual, audio, and UI helpers**. This project contains zero macros, automated gameplay, packet manipulation, or unfair gameplay advantages.

## Technology Stack

* **Launcher & UI:** Rust, Tauri v2, WebView2
* **Minecraft Runtime:** Java 21 (Eclipse Temurin / Adoptium), Fabric Loader 1.21.11
* **Mod Distribution:** Modrinth API v2 (`api.modrinth.com`) with SHA-512 hash checks

## License

This project is licensed under the **MIT License**.
