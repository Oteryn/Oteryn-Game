//! What the round sign of an option says while the pointer rests on it.
use super::Row;

impl Row {
    /// What the option does, and its unit or limits, in the words of the catalog.
    pub fn help(self) -> &'static str {
        help(self.id)
    }
}

/// The explanation of a row or of a list that is no row, by its name.
pub fn help(id: &str) -> &'static str {
    match id {
        "controls.mouse" => {
            "Right-handed or left-handed mouse. Left-handed swaps the left and the right button in the whole game."
        }
        "controls.rotation" => {
            "Hold this key and press an arrow to turn your character without taking a step."
        }
        "controls.keyboard_delay" => {
            "The shortest time between two repeats of a key that you hold, from 0 to 1000 ms. The first press always works at once. The system setting above replaces this value while it is on."
        }
        "controls.default_delay" => {
            "Held keys repeat as fast as your operating system sets it. Turn this off to choose the delay yourself below."
        }
        "controls.move_whole_stack" => {
            "Dragging a stack moves all of it at once; with Ctrl the game asks for the amount. When off it is the other way round: a drag asks and Ctrl moves everything."
        }
        "controls.scheme" => {
            "Regular: the right button opens a menu. Classic: the right button uses, attacks and loots, and Ctrl opens the menu. Smart left click: the left button picks the fitting action by itself."
        }
        "controls.turn_towards_move" => {
            "Your character turns to the side to which it walks. When off it keeps looking where it looked before the step."
        }
        "controls.smart_walk" => {
            "Two arrows held together make your character walk diagonally. When off only the arrow that you pressed last counts."
        }
        "controls.talk_on_right_click" => {
            "With Regular controls, a right click on a nearby NPC greets them and starts the talk. When off the click opens the menu. Classic controls always greet."
        }
        "diagnostics.log_level" => {
            "How much the client writes to its log file: only warnings, also general information, or every detail. More detail helps when you report a problem."
        }
        "diagnostics.overlay" => {
            "A small panel over the game with technical data: frame rate, connection, network traffic, position and memory. It refreshes twice a second."
        }
        "graphics.fullscreen" => {
            "The game fills the whole monitor, without a window frame. Turn this off to play in a window."
        }
        "graphics.vsync" => {
            "New frames wait for the monitor, so the picture does not tear. Without it the client may draw more frames than the monitor shows."
        }
        "graphics.integer_scaling" => {
            "Tiles are drawn only at whole multiples of their original size, so every pixel stays equally large and sharp. The map may become a little smaller."
        }
        "graphics.even_scaling" => {
            "Tiles are drawn only at two, four, six and so on times their original size. This is stricter than whole multiples and replaces that option while it is on."
        }
        "graphics.world_zoom" => {
            "How close the game map is, in percent. More than 100 shows fewer and larger tiles in the same place; less than 100 shows more of the surroundings. Far from your character these lie in mist, where you see only the ground and walls that you have already passed, as you remember them, and never creatures, players, items or traps. Ctrl with the mouse wheel over the map, or with = and -, changes it as well. Texts do not change."
        }
        "graphics.monitor" => {
            "The monitor on which the game is shown, counted from 1. With 0 the game stays on the monitor where its window is now."
        }
        "graphics.engine" => {
            "The graphics interface of the system that draws the game. Try another one if the picture flickers or the game runs slowly. It is used from the next start of the client."
        }
        "graphics.antialiasing" => {
            "Smooths the edges of drawn shapes by sampling each pixel four times. Off keeps them sharp and is easier for the graphics card."
        }
        "graphics.limit_enabled" => {
            "Uses the limit below while the game window is active, which keeps the computer cooler and quieter. When off the client draws as many frames as it can."
        }
        "graphics.frame_limit" => {
            "The most frames per second while the game window is active, up to 500. With 0 there is no limit."
        }
        "graphics.background_limit" => {
            "The most frames per second while you work in another window, from 1 to 500. A low value saves power and leaves the computer free for other programs."
        }
        "graphics.show_fps" => {
            "Shows how many frames per second the client really draws, in the top-left corner of the map."
        }
        "graphics.show_latency" => {
            "Shows in the top-left corner how long the server took to answer your last command, in milliseconds. The colour tells whether that is fast or slow."
        }
        "effects.enabled" => {
            "Draws magic effects and flying missiles on the map. When off they are hidden, but damage numbers and spoken words have their own options."
        }
        "effects.lights" => {
            "Makes night and caves dark and lets torches, spells and items shine. When off the whole map is fully bright."
        }
        "effects.weather" => {
            "Draws fog, clouds, rain, snow and storms over the map outdoors. When off the map stays clear in any weather."
        }
        "effects.serene" => {
            "Shows a mark with the harmony points of a monk while the monk is in the Serene state."
        }
        "effects.own_opacity" | "effects.other_opacity" | "effects.creature_opacity" => {
            "How strongly the spells and missiles of this group are drawn, in percent. At 100 they are fully visible, lower values let the map show through, and 0 hides them."
        }
        "hud.boss_opacity" => {
            "How strongly the danger areas of bosses are drawn, in percent. They ignore the other opacity values. Be careful: 0 hides them, and you will not see where to step away."
        }
        "effects.clouds" => {
            "How much cloudy and rainy weather darkens the map outdoors, in percent. With 0 the weather does not darken anything. It needs lights to be on."
        }
        "graphics.ambient" => {
            "The least light that every place has, in percent. Raise it to see more at night and in caves. With 0 dark places stay dark. It needs lights to be on."
        }
        "graphics.indoor" => {
            "Makes places underground and under a roof darker, in percent. With 0 they are as bright as the open air. It needs lights to be on."
        }
        "graphics.separator" => {
            "Darkens the floors that you see below your character, in percent, so that edges and drops are easier to notice. With 0 they look like your own floor. It needs lights to be on."
        }
        "graphics.floor_fade" => {
            "How long a roof or an upper floor takes to fade when you walk under it or out again, from 0 to 1000 ms. With 0 it appears and disappears at once."
        }
        "hud.conditions_bar_all" => {
            "Shows icons such as poison, haste or fight in the status bar. When off none of them appears there; the table below chooses single ones."
        }
        "hud.conditions_hud_all" => {
            "Shows icons such as poison, haste or fight on the map next to your character. When off none of them appears there; the table below chooses single ones."
        }
        "hud.status_bars" => {
            "The wide bar next to the map with your health, mana, conditions, level and skills. A right click on it opens its own menu."
        }
        "hud.status_visible" => {
            "The part of the side panel with your health and mana bars, soul points and stamina. When off it gives its place to other windows."
        }
        "hud.classic_status_bars" => {
            "Shows the health bar and the mana bar inside the status panel at the side. When off the panel keeps only its other lines."
        }
        "hud.status_compact" => {
            "Shortens the status line to your vital points and the last message. When off it also names the movement, the sound and the key hints."
        }
        "hud.player_enabled" => {
            "Everything that is drawn around your own character: name, bars, arcs, marks and icons. When off all of it is hidden, whatever the options below say."
        }
        "hud.player_bars" => {
            "Shows the small bars above your character. When off the health, mana and harmony bars are hidden together."
        }
        "hud.own_name" => {
            "Writes the name of your character above it on the map. Other players still see your name when it is off."
        }
        "hud.health" => {
            "Shows the health bar above your character. It needs the bars of your character to be on."
        }
        "hud.mana" => {
            "Shows the mana bar above your character, and the mana shield while you have one. It needs the bars of your character to be on."
        }
        "effects.harmony" => {
            "Shows the harmony points of a monk, from 0 to 5, with the bars of your character. Other vocations see no difference."
        }
        "hud.harmony_left" => {
            "Puts the harmony points of a monk next to the left arc, which shows health. When off they stand next to the right arc with the mana."
        }
        "hud.own_marks" => {
            "Shows the small signs next to your own character, such as your skull, party shield or guild emblem."
        }
        "hud.other_marks" => {
            "Shows the small signs next to other characters and creatures, such as skulls, party shields and guild emblems."
        }
        "hud.npc_icons" => {
            "Shows a speech bubble next to NPCs, so you can see who offers talk, trade or a quest."
        }
        "hud.other_enabled" => {
            "Everything that is drawn around other players, creatures and NPCs: names, health bars, marks and icons. When off all of it is hidden, whatever the options below say."
        }
        "hud.player_names" | "hud.creature_names" => {
            "Writes the names of this group above them on the map. When off you still see the name when you look at them."
        }
        "hud.other_health" => {
            "Shows a health bar above other players and creatures. Its colour goes from green to red as they lose health."
        }
        "hud.health_circle" => {
            "Draws curved bars around your character on the map. When off none of the arcs below is shown."
        }
        "hud.health_arc" => {
            "The left arc beside your character, which empties as you lose health. It needs the arcs to be on."
        }
        "hud.mana_arc" => {
            "The right arc beside your character, which empties as you use mana. It needs the arcs to be on."
        }
        "hud.experience_arc" => {
            "An arc that shows how far you are to your next level. It needs the arcs to be on."
        }
        "hud.skill_arc" => {
            "An arc that shows the progress of one skill to its next point. You choose the skill with the Tracked Skill option."
        }
        "hud.tracked_skill" => {
            "The skill whose progress the skill arc shows. It has no effect while that arc is off."
        }
        "hud.arc_preset" => {
            "Three ready sizes for the arcs. Custom keeps the width and height that you set below."
        }
        "hud.arc_distance" => {
            "How far the arcs stand from your character, from 0 to 120. Higher values leave more free space between them."
        }
        "hud.arc_opacity" => {
            "How strongly the arcs are drawn, in percent. Lower values let the map show through, and 0 makes them invisible."
        }
        "hud.arc_size" => {
            "Sets the width and the height of the arcs together, from 20 to 120. It replaces values that you chose for each one."
        }
        "hud.arc_width" | "hud.arc_height" => {
            "Changes only this side of the arcs, from 20 to 120, so that they can be round or stretched. The size preset then becomes Custom."
        }
        "hud.status_bar_bottom" => {
            "Moves the status bar from above the map to below it, next to the action bars."
        }
        "hud.status_bar_experience" => {
            "Adds your level and a bar with the way to the next one to the status bar."
        }
        "hud.status_bar_magic"
        | "hud.status_bar_fist"
        | "hud.status_bar_club"
        | "hud.status_bar_sword"
        | "hud.status_bar_axe"
        | "hud.status_bar_distance"
        | "hud.status_bar_shielding"
        | "hud.status_bar_fishing" => {
            "Adds this skill to the status bar, with its value and the progress to the next point. When off it is only in the Skills window."
        }
        "hud.status_bar_style" => {
            "How the bars are arranged: Compact is low, Large has higher bars, and Parallel puts experience beside health and mana."
        }
        "hud.resource_values" => {
            "Writes your current hit points and mana as numbers on the bars of the status panel. When off you see only the bars."
        }
        "hud.resource_soul" => {
            "Adds your soul points to the status panel. Some spells, such as those that create runes, use them up."
        }
        "hud.resource_stamina" => {
            "Adds your remaining stamina in hours and minutes to the status panel. It is refreshed every 30 seconds."
        }
        "hud.resource_conditions" => {
            "A second switch for the condition icons next to your character. When off none of them is drawn on the map; the status bar keeps its own."
        }
        "hud.resource_rest" => {
            "Shows the icons for a resting area and for hunger. When off they are hidden both on the map and in the status bar."
        }
        "hud.resource_combo" => {
            "Adds the harmony points of a monk as a number out of 5 to the status panel."
        }
        "interface.animated_cursor" => {
            "The game pointer has moving pictures. It works only with the game's own pointer, so turning it on ends the use of the system pointer."
        }
        "interface.large_cursor" => {
            "Draws the game pointer twice as large, which is easier to find on a big monitor. Turning it on ends the use of the system pointer."
        }
        "interface.system_cursor" => {
            "Uses the mouse pointer of your computer instead of the game's own. This turns off the animated and the large game pointer."
        }
        "interface.confirm_copy_link" => {
            "Asks before the client copies a chat text that contains a web link. When off the text is copied at once."
        }
        "interface.expiry_inventory" => {
            "Shows the time or the charges that are left on the items your character wears."
        }
        "interface.expiry_containers" => {
            "Shows the time or the charges that are left on items in backpacks and other open containers."
        }
        "interface.expiry_unused" => {
            "Also marks items that you have not used yet and that still have their full time or charges. When off only items already in use are marked."
        }
        "interface.highlight_mouse_target" => {
            "Brightens the creature or item on the map that a click would reach, so you do not hit the wrong one."
        }
        "interface.top_menu" => {
            "Shows the toolbar with the buttons of the game windows. When off you open those windows with their hotkeys."
        }
        "interface.tooltips" => {
            "Small explanations beside the pointer when it rests on a button, item or creature. The round signs in these options always answer."
        }
        "interface.tooltip_delay" => {
            "How long the pointer must rest before an explanation appears, from 0 to 3000 ms. With 0 it appears at once."
        }
        "interface.scale" => {
            "Make all windows, bars and texts larger or smaller. The new scale takes effect when you let go of the slider."
        }
        "interface.creature_scale" => {
            "Size of the names, health bars and marks around characters and creatures, from 50 to 200 percent. It is multiplied with the interface scale."
        }
        "interface.speech_scale" => {
            "Size of the words that characters, creatures and NPCs speak over the map. Texts in the chat window keep their own size."
        }
        "interface.value_scale" => {
            "Size of the numbers that fly up over the map for damage, healing and experience."
        }
        "interface.crosshair" => {
            "Marks the tile under the pointer on the map, so you see exactly where a click or a rune will go."
        }
        "interface.crosshair_style" => {
            "How the marked tile looks: only its corners, a full frame, or a frame that moves. It has no effect while the crosshair is off."
        }
        "action_bars.cooldown_bar" => {
            "Shows a row of icons for the spells and spell groups that you cannot use again yet."
        }
        "game_window.loot_style" => {
            "Colours item slots by how valuable the item is, as a full frame or only at the corners. None shows all items alike."
        }
        "console.auto_private_tabs" => {
            "A private message from a new person opens a chat tab of its own. When off the message appears in the tab that you have open."
        }
        "console.events" => {
            "Writes game events to the chat, such as a new level or skill point and defeated bosses. Warnings are always shown."
        }
        "console.information" => {
            "Writes to the chat what you see when you look at something, and what loot a creature left."
        }
        "console.join_leave" => {
            "Writes to a chat channel who enters it and who leaves it. When off you are still told if you are removed from a channel."
        }
        "console.levels" => "Writes the level of the speaker behind the name in every chat line.",
        "console.seconds" => {
            "Adds seconds to the time in front of chat lines. It has no effect while the time is not shown."
        }
        "console.status" => {
            "Writes to the chat what happens to your own character: hits, wounds, healing and gained experience."
        }
        "console.others_status" => {
            "Writes to the chat the hits, healing and experience of players and creatures around you. In a large fight this adds many lines."
        }
        "console.timestamps" => {
            "Writes the time of each message in front of it, in hours and minutes of your computer's clock."
        }
        "console.drag_locked" => {
            "Keeps a floating chat window where it is, so you cannot drag it by accident. Turn this off to move it."
        }
        "console.local" | "console.private" | "console.guild" | "console.public"
        | "console.party" => {
            "Shows this kind of messages in the chat. When off they are only hidden, not deleted, and come back when you turn it on."
        }
        "console.mode_labels" => {
            "Writes the way of speaking in front of each line, for example [Say]. When off only the colour tells it."
        }
        "console.dropped" => {
            "Writes a note to the chat when messages came too fast and some were lost on the way."
        }
        "console.feedback" => {
            "Shows above the input line why the server refused a message that you sent, for example because you are muted."
        }
        "console.font_size" => {
            "Height of the letters in the chat window, from 10 to 32 pixels. Larger letters show fewer lines at a time."
        }
        "console.lines" => {
            "How many of the newest lines a chat tab shows, from 1 to 1000. Older lines are left out."
        }
        "game_window.own_spells" => {
            "Draws the effects and missiles of your own spells and runes. When off your spells still work, but you do not see them."
        }
        "game_window.other_spells" => {
            "Draws the effects and missiles of other players. Hiding them makes a crowded fight clearer; creature attacks stay visible."
        }
        "game_window.values" => {
            "Lets numbers fly up over the map for damage, healing and gained experience. When off you find them only in the chat and the analysers."
        }
        "game_window.loot" => {
            "Shows over the map what a killed creature left. It needs messages in the game window to be on."
        }
        "game_window.target" => {
            "How the creature that you attack is marked on the map: a frame around it, a red tint, both, or nothing."
        }
        "game_window.pvp" => {
            "Draws a red frame around characters with a skull, so you notice dangerous players early."
        }
        "game_window.loot_highlight" => {
            "Draws a yellow frame around corpses that you can loot, so none is missed on the ground."
        }
        "game_window.messages" => {
            "Shows game texts directly over the map. When off none of the kinds below appears there, and you read them in the chat."
        }
        "game_window.boosted_messages" => {
            "Shows over the map which creature is boosted today, when you enter the game."
        }
        "game_window.hotkey_messages" => {
            "Shows over the map what a hotkey did with an item, for example how many of it are left."
        }
        "game_window.private_messages" => {
            "Shows private messages to you over the map as well, so you see them while the chat is on another tab."
        }
        "game_window.store_messages" => {
            "Shows over the map what the Store reports, for example that a purchase has arrived. The chat keeps these texts too."
        }
        "game_window.attack_animation" => {
            "Shows hits with short marks: a black square around the creature that hit you, a strike on the target and a flash on your character."
        }
        "game_window.combat_frames" => {
            "Draws a square around your opponent on the map: red while you attack it, green while you only follow it."
        }
        "game_window.fit_viewport" => {
            "Makes the map as large as its window allows. Drag the edges of the map to resize that window, and then the bar at its top to move it. Resetting the window layout gives the map the whole place again."
        }
        "game_window.upper_pane_height" => {
            "Height of the status bar area at the map, from 0 to 600 pixels. With 0 it is as high as its content."
        }
        "game_window.offline_training" => {
            "Shows over the map how your skills grew while you trained offline, when you come back."
        }
        "game_window.banner" => {
            "Shows large announcements over the map, for example for a new title. When off they do not cover the game."
        }
        "game_window.auto_reconnect" => {
            "After your character dies, the client confirms the death window by itself after two seconds. When off it waits for your click."
        }
        "game_window.potion_messages" => {
            "Shows the words of your own character over the map when it drinks a potion."
        }
        "action_bars.bottom_lock" | "action_bars.left_lock" | "action_bars.right_lock" => {
            "Nothing can be dragged onto or off the bars of this side, and their buttons cannot be changed by accident. They still work."
        }
        "action_bars.cooldown_numbers" => {
            "Writes on a button how many seconds are left until you can use it again. It needs cooldowns to be on."
        }
        "action_bars.graphical_cooldown" => {
            "Darkens a button that you cannot use yet; the shade shrinks as the waiting time runs out. It needs cooldowns to be on."
        }
        "action_bars.show_hotkey" => {
            "Writes on each button the key that triggers it. Buttons without a key show nothing."
        }
        "action_bars.show_spell_parameters" => {
            "Writes on a spell button the words that you added to the spell, for example a player's name."
        }
        "action_bars.visible" => {
            "Shows the bars with your spells, items and texts. When off all of them disappear, but their hotkeys stay set."
        }
        "action_bars.three_rows" => {
            "Arranges a bar in three rows of four buttons instead of one long row. The second and third bar of a side have no place then."
        }
        "action_bars.labels" => {
            "Writes the name of the spell, item or text on its button. When off you see only the picture."
        }
        "action_bars.amounts" => "Writes on an item button how many of this item you carry.",
        "action_bars.cooldowns" => {
            "Shows on the buttons which actions you must wait for. When off neither the numbers nor the shade appear."
        }
        "action_bars.tooltips" => {
            "Explains a button when the pointer rests on it, with the spell, its mana cost and its key."
        }
        "action_bars.auto_insert" => {
            "Puts a spell that you have just learned on the first free button. When off you place new spells yourself."
        }
        "action_bars.bottom_all"
        | "action_bars.bottom_1"
        | "action_bars.bottom_2"
        | "action_bars.bottom_3" => {
            "Choose which of the three bars below the map you see. All turns them on or off together; a hidden bar keeps its buttons."
        }
        "action_bars.left_all"
        | "action_bars.left_1"
        | "action_bars.left_2"
        | "action_bars.left_3"
        | "action_bars.right_all"
        | "action_bars.right_1"
        | "action_bars.right_2"
        | "action_bars.right_3" => {
            "Choose which of the three bars on this side of the map you see. All turns them on or off together; a hidden bar keeps its buttons."
        }
        "misc.character_sort_column" => {
            "The column by which the character list is sorted after you log in: name, status, world, level or vocation."
        }
        "misc.character_sort_descending" => {
            "Turns the order of the character list around, so that for example the highest level comes first."
        }
        "misc.confirm_store_purchase" => {
            "Shows the price and asks once more before you buy something in the Store. When off one click buys it at once."
        }
        "misc.stay_logged_in" => {
            "Keeps your account signed in until you close the client, so you can change characters without the password."
        }
        "misc.remember_device" => {
            "Keeps you signed in even after the client restarts. The sign-in, not your password, is kept in the protected store of your system. Do not use this on a shared computer."
        }
        "misc.quick_login" => {
            "Skips the character list and enters the game with the character that you played last, if it is available."
        }
        "misc.logout" => {
            "The logout key opens a question first. When off it logs your character out at once, so a wrong key press can end your hunt."
        }
        "misc.exit" => {
            "Closing the game window opens a question first. When off the client closes without asking."
        }
        "misc.connection" => {
            "Sends every small command to the server at once instead of collecting a few. This can lower the delay but sends more packets. It is used from your next login."
        }
        "gameplay.confirm_stow" => {
            "Asks before everything inside a container goes to your stash. When off it goes there at once."
        }
        "gameplay.warn_recursive_sort" => {
            "Asks before a sort that also changes the containers inside a container, because its old order cannot be brought back."
        }
        "gameplay.confirm_managed_move" => {
            "Asks before the content of a container is spread over the containers that you chose for each kind of loot. When off it is moved at once."
        }
        "gameplay.allow_inspection" => {
            "Every player may look at your equipment and details. When off only players to whom you gave permission can do that."
        }
        "gameplay.loot_click" => {
            "Which click on a corpse collects its loot at once. Right click works only with Classic controls; with the others it opens the menu."
        }
        "gameplay.sort_recursive" => {
            "Sorting a container also sorts the containers inside it. This is only the starting choice; you can change it for each sort."
        }
        "gameplay.open_containers_maximised" => {
            "A container opens with all its rows. When off it opens only as high as its items need."
        }
        "gameplay.inspect" => {
            "Adds the entry for inspecting a player to the menu that a right click on them opens."
        }
        "gameplay.chase" => {
            "When you walk by hand during an attack, your character stops running after the target. When off it goes on chasing after your step."
        }
        "gameplay.secondary_loot" => {
            "A right click loots all corpses next to your character at once. Ctrl and right click then opens the menu."
        }
        "sound.anthem" => {
            "Plays the title music on the login screen while the client window is active. It stops when you enter the game."
        }
        "sound.enabled" => {
            "Switches all sounds and music of the client on or off. The volumes below keep their values while it is off."
        }
        "sound.master" => {
            "The volume of everything you hear, in percent. All other volumes are a share of this one, so 0 silences the whole client."
        }
        "sound.ambient" => {
            "How loud the sounds of the surroundings are, such as wind, water or caves, as a share of the master volume."
        }
        "sound.music" => {
            "How loud the music is, as a share of the master volume. With 0 you hear the sounds without music."
        }
        "sound.item" => {
            "How loud eating, drinking and moving items are, as a share of the master volume. The options below switch these sounds off one by one."
        }
        "sound.event" => {
            "How loud the sounds of special game events are, as a share of the master volume. With 0 they are silent."
        }
        "sound.ui" => {
            "How loud the sounds of windows, chat, party and friends are, as a share of the master volume. The options below switch them off one by one."
        }
        "ui_sound.eating" => {
            "Plays a sound when you eat food or drink a potion. Its volume follows the item volume."
        }
        "ui_sound.move_item" => {
            "Plays a sound when you move an item to a bag, to the ground or onto your character. Its volume follows the item volume."
        }
        "battle_sound.own_volume"
        | "battle_sound.other_volume"
        | "battle_sound.creature_volume" => {
            "How loud the battle sounds of this group are, as a share of the master volume. With 0 the group is silent."
        }
        "battle_sound.own_spells" | "battle_sound.other_spells" => {
            "Switches all spell sounds of this group. When off the attack, healing and support sounds below are silent too."
        }
        "battle_sound.own_attacks"
        | "battle_sound.other_attacks"
        | "battle_sound.creature_attacks" => {
            "Plays the sounds of attack spells from this group, such as strikes, waves and explosions."
        }
        "battle_sound.own_healing"
        | "battle_sound.other_healing"
        | "battle_sound.creature_healing" => {
            "Plays the sounds of spells with which this group heals itself or others."
        }
        "battle_sound.own_support"
        | "battle_sound.other_support"
        | "battle_sound.creature_support" => {
            "Plays the sounds of helping spells from this group, such as haste, light or protection."
        }
        "battle_sound.own_weapons" | "battle_sound.other_weapons" => {
            "Plays the sounds of weapon hits and shots from this group. Spells have their own options."
        }
        "battle_sound.creature_noises" => {
            "Plays the sounds that creatures make by themselves, such as growls and roars, also when they do not attack."
        }
        "battle_sound.creature_death" => {
            "Plays a sound when a creature dies near you. The sound of your own death does not depend on this."
        }
        "ui_sound.chat" => {
            "Switches the sounds of all chat messages. When off none of the kinds below makes a sound."
        }
        "ui_sound.global"
        | "ui_sound.guild"
        | "ui_sound.local_chat"
        | "ui_sound.npc"
        | "ui_sound.party_messages"
        | "ui_sound.private" => {
            "Plays a sound when a message of this kind arrives. It needs chat sounds to be on."
        }
        "ui_sound.private_without_tab" => {
            "Plays a sound of its own when someone writes to you privately and has no chat tab yet, so you do not miss a new talk."
        }
        "ui_sound.raid" => {
            "Plays a sound when the server announces a raid of creatures. It needs chat sounds to be on."
        }
        "ui_sound.system" => {
            "Plays a sound for messages from the game itself, such as warnings or a new level. It needs chat sounds to be on."
        }
        "ui_sound.interaction" => {
            "Plays a sound when you open a container or when an NPC conversation starts or changes."
        }
        "ui_sound.party" => {
            "Plays a sound when someone joins your party or leaves it. Party chat has its own option."
        }
        "ui_sound.vip" => {
            "Plays a sound when a friend from your VIP list logs in or out, if you chose to be told about that friend."
        }
        "screenshots.automatic" => {
            "The client takes a picture by itself when one of the chosen events happens. When off only the screenshot key takes pictures."
        }
        "screenshots.game-only" => {
            "Saves only the map with your character. When off the picture shows the whole window with the chat and the side panels."
        }
        "screenshots.backlog" => {
            "Also saves pictures from the seconds before an event, from 0 to 10. They are kept in memory until then, so a higher value uses more of it. With 0 nothing is kept."
        }
        "screenshots.reward_chest" => {
            "Takes a picture when you find a treasure, such as the reward of a quest chest."
        }
        "screenshots.achievement" => {
            "Takes a picture at the moment your character earns a new achievement."
        }
        "screenshots.bestiary-unlock" => {
            "Takes a picture when your kills open a new stage of a creature in the Bestiary."
        }
        "screenshots.bestiary-complete" => {
            "Takes a picture when you have killed enough of a creature to finish its whole Bestiary entry."
        }
        "screenshots.boss" => "Takes a picture when a boss that you fought is defeated.",
        "screenshots.death" => {
            "Takes a picture every time your character dies, whoever killed it. While it is on, the two options for creature and player kills are not used."
        }
        "screenshots.pve" => {
            "Takes a picture when a creature or the surroundings kill your character, without the part of another player."
        }
        "screenshots.pvp" => {
            "Takes a picture when another player kills your character. Deaths by creatures have their own option."
        }
        "screenshots.kill" => {
            "Takes a picture when your character gives the last hit that kills another player."
        }
        "screenshots.assist" => {
            "Takes a picture when a player dies to whose defeat you helped, but someone else gave the last hit."
        }
        "screenshots.gift" => {
            "Takes a picture when the Gift of Life saves your character from death."
        }
        "screenshots.level" => "Takes a picture at the moment your character reaches a new level.",
        "screenshots.skill" => {
            "Takes a picture when one of your skills, such as sword fighting or magic, goes up by a point."
        }
        "screenshots.low-health" => {
            "Takes a picture when your health falls to 4 percent or less and your character is still alive."
        }
        "screenshots.player-attacking" => {
            "Takes a picture when another player starts a fight with you, once for each fight."
        }
        "screenshots.record-damage" => {
            "Takes a picture when you deal more damage in one hit than ever since the Impact Analyser was last reset."
        }
        "screenshots.record-healing" => {
            "Takes a picture when you heal more at once than ever since the Impact Analyser was last reset."
        }
        "screenshots.valuable-loot" => {
            "Takes a picture when a creature leaves an item that you track in the Drop Tracker."
        }
        "interface.theme" => {
            "Changes the colours and frames of all windows, on the login screen as well as in the game. You see the choice at once; Cancel brings the old one back."
        }
        "interface.language" => {
            "The language of buttons, messages and explanations in the client. What other players write is not translated. Restart the client to see the change."
        }
        "sound.device" => {
            "The speakers or headphones that play the game. System default follows the device that your computer uses for other programs."
        }
        "hud.skill_order" => {
            "The order of the skills in the Skills window, from top to bottom. The arrows move a skill up or down by one place."
        }
        "screenshots.folder" => {
            "The place on your disk where the client saves its pictures. Type a full path and click Use folder; an empty field brings back the default place."
        }
        "hotkeys.set" => {
            "A preset holds a whole set of keys. Make one for each character or way of playing and change all keys with one click."
        }
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Page, THEME, find, rows};
    use super::help;
    use oteryn_client_ui::localization::{self, Language};

    /// The lists that are no rows.
    const LISTS: [&str; 5] = [
        "interface.language",
        "sound.device",
        "hud.skill_order",
        "screenshots.folder",
        "hotkeys.set",
    ];

    #[test]
    fn every_row_of_every_page_has_an_explanation_in_every_language() {
        let theme = find(Page::Interface, THEME.id).into_iter();
        let rows = std::iter::once(&Page::Basic)
            .chain(Page::CATEGORIES.into_iter().flatten())
            .flat_map(|page| rows(*page).iter().copied())
            .chain(theme)
            .map(|row| (row.id, row.label));
        for (id, label) in rows.chain(LISTS.map(|id| (id, ""))) {
            let text = help(id);
            assert!(text.len() > 40, "{id}: {text:?}");
            assert_ne!(text, label, "{id}");
            assert!(localization::known(text).is_some(), "{id} is in no catalog");
            for language in Language::ALL {
                let translated = localization::translate(language, text);
                assert!(translated.len() > 40, "{id} in {language:?}");
                assert_eq!(
                    translated == text,
                    language == Language::En,
                    "{id} in {language:?}"
                );
            }
        }
    }
}
