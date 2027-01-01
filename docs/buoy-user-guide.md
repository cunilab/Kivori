# Kivori Buoy user guide

Buoy (model KV-B1) is the Kivori with a round screen and one touch sensor.

## Plug in and set up

1. Open Kivori and connect Buoy with a USB data cable. Setup opens when Kivori first sees Buoy.
2. Check the firmware. If Kivori offers an update, keep Buoy plugged in until it reconnects.
3. Kivori looks for Claude Code, Codex, Antigravity CLI, OpenCode and GitHub Copilot CLI. To get alerts, read the prompt and confirm **Turn on alerts**. You can still see usage if you skip alerts.
4. Choose the first display. Pick AI usage and clock faces by clicking their pictures. Tap Buoy once when asked, then go to **Home**.

You can skip any step. The same choices are in **Device**, **AI accounts**, **Displays** and **Touch**. To reopen the walkthrough, go to **Settings** → **Run setup again**.

Home shows a picture of the screen when Buoy reports it. Your settings stay available after unplugging. They reach Buoy the next time it connects.

## Displays and touch

In **Displays**, switch displays on or off and drag them into order. The arrow buttons move a display up or down with the keyboard. Keep at least one display on. Click a picture to choose its face, or tab to the face group and use the arrow keys. You can also choose the clock format, brightness and sound volume. A short tone plays at the new volume. Zero volume and Quiet mode are silent.

**Sea with ring** shows your weekly limit in the water. The ring shows your 5-hour limit when the account reports one. **Sea with labels** names the limit shown in the water and shows the other limit as text when available.

**Change displays by itself** lets Buoy return to the first display after a while and show timely updates. **Welcome back** needs this switch. It can show how many agents finished or need you while the computer was locked. Agent alerts can still appear with automatic display changes off.

One tap moves to the next display. Three quick taps tickle Buoy. A double tap acts on the current display.

| Display | Double tap |
| --- | --- |
| AI usage | Show the next account. |
| Clock | Show the date. |
| Agents | Open the agent that needs you. |
| Focus timer | Start or pause the 25-minute timer. Hold to stop it and reset to 25:00. |
| Music | Play or pause. |
| Computer load | Switch between processor and memory. |

In **Touch**, choose what holding your finger does. Quiet mode pauses sounds and pop-ups until you hold again. Microphone mute needs a microphone and working audio service. Lock computer works on Windows and on Linux desktops that support the lock request. The page explains when a choice is unavailable, including Lock computer on macOS.

Music needs a player that shares what is playing with the desktop. On Windows, the bars follow a small peak level from the default sound output while the Music display is visible and playback is active. Only the level goes over USB. Kivori opens no audio recording stream and saves no audio or peak readings. The bars rest on macOS and Linux. Welcome back needs the desktop to report lock and unlock. Buoy gets clock time from the computer.

## Alerts and privacy

Alerts can tell you when an agent needs you or finishes, when usage is low, and when a limit resets. On a **Needs you** alert, tap to open the agent, or hold to be reminded in ten minutes. Kivori opens the agent window when it can find and focus it. Otherwise it opens Kivori or asks for your attention. Buoy never answers or approves anything for an agent.

In **AI accounts**, turn on alerts for an account and choose **Test alert** to send a five-second **Needs you** alert. Buoy uses its regular alert sound and volume. Quiet mode hides and silences it. When **Hold** is set to **Quiet mode**, hold Buoy to leave Quiet mode. The app can confirm receipt. A real alert takes priority over the test. This checks the link from Kivori to Buoy. To refresh usage, choose **Read usage again** beside the usage switch.

Kivori asks the official Claude Code, Codex, Antigravity CLI, OpenCode and GitHub Copilot CLI programs for usage. Those programs may connect to their own services. Kivori keeps account names, preferences and alert events on this computer. Buoy gets its readings over USB. Kivori does not read your credential files, prompts or replies.

**Turn on alerts** and **Update alerts** let you review and confirm the changes in **AI accounts**. **Show details** lists each file, the changes and any backup. Antigravity CLI uses a named hook entry, OpenCode uses a plugin file and Copilot CLI gets a Kivori hooks file of its own. Restart open agent sessions after updating alerts. You can turn them off in **AI accounts**. Account searches and usage reads pause when Buoy is unplugged.

Claude Code questions and plan approvals can raise **Needs you**. Codex 0.180.0 and newer can raise it for blocking and asynchronous questions. An asynchronous question stays on **Needs you** after the turn ends. Sending a message in the session, interrupting it or closing it clears the alert. A skipped or unanswered question clears after 30 minutes without news.

Antigravity CLI groups each quota by model. Buoy shows the tightest limit and can show when the agent is working, asks a question or finishes. Permission waits are not shown. If the CLI stops sending updates, a Working session goes quiet after 60 minutes and a question after 12 hours.

OpenCode shows agent work, questions, permissions and failed turns. Permission replies and question replies or cancellations clear their waits. When OpenCode confirms there is no plan limit, Buoy 0.1.3 or later shows **No limit** with today's tokens while the reading is current. Buoy 0.1.4 shows **Limits unavailable** when Kivori cannot read the limits. Earlier firmware shows the last available limit or unknown usage. OpenCode Go and Console plan readings are shown as usage percentages.

GitHub Copilot CLI shows the month's AI credits left, working, **Needs you** for a permission request or a question, and finished or failed turns. Copilot sends nothing when you refuse a request, so **Needs you** can stay until your next message.

## If something goes wrong

- **The device does not connect.** Try a USB cable that carries data and plug it directly into the computer. On Linux, use the USB access help in **Device** if Kivori cannot open it.
- **The Home picture is unavailable.** Check the USB connection and open **Device** to see if the app offers a firmware update. Older firmware can still show its displays without sending a picture back.
- **Usage or time is missing.** Open Kivori and check that the computer is awake. In **AI accounts**, use **Look again** or check the account’s last reading. Old numbers are marked as such.
- **Alerts do not arrive.** Check **AI accounts** for an explanation. If Codex cannot confirm trust, open `/hooks` in Codex, then use **Check trust again** in Kivori.
- **The update failed.** Open **Device** → **Firmware** → **Restore with the BOOT button** and follow the steps. Connect only the device you want to restore. If asked, match the model or the picture on the chooser. Use **I’m not sure** if you cannot identify the device.
