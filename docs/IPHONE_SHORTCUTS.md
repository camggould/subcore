# iPhone Setup Guide — Apple Shortcuts, iCloud Focus & Push Notifications

Subcore treats your **Mac as the always-on neural hub** and your **iPhone as the primary sensory + interaction edge** over Tailscale. This guide sets up two-way iPhone integration in ~5 minutes with zero paid services or App Store builds.

---

## 1. Expose Your Mac Hub Over Tailscale HTTPS

On your Mac, while Subcore is running (`cargo run` on port `8080`):

```bash
tailscale serve --bg 8080
```

Your private hub URL is now:

```text
https://<your-mac>.<your-tailnet>.ts.net
```

Open it in iPhone Safari and tap **Share → Add to Home Screen** for a full-screen mobile companion app.

> **Optional Security Token:** Set `IOS_INGEST_TOKEN=some-random-secret` in `.env` on your Mac and include `Authorization: Bearer some-random-secret` in your Shortcuts headers.

---

## 2. iPhone → Mac Sensory Automations (Apple Shortcuts)

Each automation uses the built-in **Get Contents of URL** action with:
- **URL:** `https://<your-mac>.<your-tailnet>.ts.net/api/ingest/ios`
- **Method:** `POST`
- **Headers:** `Content-Type: application/json` *(plus `Authorization: Bearer <IOS_INGEST_TOKEN>` if configured)*
- **Request Body:** JSON

### A. Approaching Home / Commute Arrival (Triggers Stage 1 Arrival Reflex!)
1. Open the **Shortcuts** app → **Automation** → **+** → **Arrive** (or **CarPlay** / **Leave Work**).
2. Choose your home location (or a ~1 km radius around home for 5–10 min early prep) and set **Run Immediately**.
3. Add **Get Contents of URL** (`POST`):
   ```json
   {
     "event_type": "arriving_home",
     "location_context": "commuting",
     "eta_home_min": 8,
     "carplay_connected": true
   }
   ```
   *What Subcore does:* Fuses the arrival transition into the Thalamus (`Approaching home`), automatically sets your WiZ bulbs to your warm arrival scene on evening or high-strain days (Tier 0 reflex, 0 LLM tokens), and protects evening recovery with Focus/DND + a gentle welcome push when you've had a tough day.

### B. Focus / Do Not Disturb Sync
1. **Automation** → **+** → **Do Not Disturb** (or **Work** / **Sleep** Focus) → **When Turning On** (and another for **When Turning Off**).
2. Add **Get Contents of URL** (`POST`):
   ```json
   {
     "event_type": "focus_change",
     "focus_mode": "dnd"
   }
   ```
   *(Send `"focus_mode": "none"` when turning off.)*

### C. Bedtime Charging (Sleep Onset + Wind-Down Reflex)
1. **Automation** → **+** → **Charger** → **Is Connected** (optionally gated by time after 9:30 PM).
2. Add **Get Contents of URL** (`POST`):
   ```json
   {
     "event_type": "charging_night",
     "location_context": "home",
     "is_charging": true
   }
   ```
   *What Subcore does:* Records bedtime onset and softly dims/warms WiZ bulbs to 2200K.

### D. Morning Wake + Apple Health Sync
1. **Automation** → **+** → **Alarm** → **Is Stopped** (Wake-Up alarm).
2. Optionally add **Find Health Samples** (Steps today, Active Energy) and pass them into **Get Contents of URL** (`POST`):
   ```json
   {
     "event_type": "wake_up",
     "location_context": "home",
     "focus_mode": "none",
     "steps_today": 140,
     "active_energy_kcal": 45
   }
   ```

### E. Travel Auto-Freeze (Protects Learned Baselines)
Whenever you send `"location_context": "travel"` (e.g., an Airport geofence or a quick Home Screen shortcut), Subcore automatically locks the **Plasticity Gate** so travel or timezone shifts never corrupt your home circadian baseline.

---

## 3. Mac → iPhone Actuators

### A. Real-Time iPhone Push Notifications (`ntfy`)
1. Install the free **ntfy** app from the iOS App Store.
2. Subscribe to a private, hard-to-guess topic name (e.g., `subcore-cam-9f4a2b8c`) on `ntfy.sh` (or your own self-hosted ntfy container on Tailscale).
3. Add to your Mac's `.env`:
   ```env
   NTFY_TOPIC_URL=https://ntfy.sh/subcore-cam-9f4a2b8c
   ```
4. Test it anytime from Subcore's **Settings → Phone & Actuators → Send Test Push** (or `POST /api/actuators/push`).

### B. Mac-Triggered iPhone Focus / Do Not Disturb (via iCloud Focus Sync)
Because macOS and iOS sync Focus Modes over iCloud, your Mac Hub can set your iPhone to Do Not Disturb with zero third-party apps:

1. On both Mac and iPhone: **System Settings / Settings → Focus → Share Across Devices → ON**.
2. On your Mac, open the **Shortcuts** app and create two 1-action shortcuts:
   - **`Subcore Evening DND`**: Action `Set Focus` → Turn **Do Not Disturb** **On** (until turned off).
   - **`Subcore Focus Off`**: Action `Set Focus` → Turn **Do Not Disturb** **Off**.
3. *(Optional)* Customize the names via `FOCUS_SHORTCUT_ON` / `FOCUS_SHORTCUT_OFF` in `.env`.
4. Test it from **Settings → Phone & Actuators** or `POST /api/actuators/focus` with `{"enabled": true}`.
