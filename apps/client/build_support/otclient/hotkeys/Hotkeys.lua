HotkeyShortcuts = {
    ["Ctrl+F1"] = "CF1",
    ["Ctrl+F2"] = "CF2",
    ["Ctrl+F3"] = "CF3",
    ["Ctrl+F4"] = "CF4",
    ["Ctrl+F5"] = "CF5",
    ["Ctrl+F6"] = "CF6",
    ["Ctrl+F7"] = "CF7",
    ["Ctrl+F8"] = "CF8",
    ["Ctrl+F9"] = "CF9",
    ["Ctrl+F10"] = "CF10",
    ["Ctrl+F11"] = "CF11",
    ["Ctrl+F12"] = "CF12",
    ["Shift+F1"] = "SF1",
    ["Shift+F2"] = "SF2",
    ["Shift+F3"] = "SF3",
    ["Shift+F4"] = "SF4",
    ["Shift+F5"] = "SF5",
    ["Shift+F6"] = "SF6",
    ["Shift+F7"] = "SF7",
    ["Shift+F8"] = "SF8",
    ["Shift+F9"] = "SF9",
    ["Shift+F10"] = "SF10",
    ["Shift+F11"] = "SF11",
    ["Shift+F12"] = "SF12",
    ["Escape"] = "Esc",
    ["Insert"] = "Ins",
    ["Delete"] = "Del",
    ["PageUp"] = "PgUp",
    ["Ctrl+PageUp"] = "CPgUp",
    ["Shift+PageUp"] = "SPgUp",
    ["Alt+PageUp"] = "APgUp",
    ["Num+Plus"] = "N+",
    ["Num+Enter"] = "NEnter",
    ["HalfQuote"] = "'",
    ["Num+/"] = "N/",
    ["Num+*"] = "N*",
    ["Num+-"] = "N-",
    ["Num+,"] = "N,",
    ["Mouse4"] = "MB4",
    ["Mouse5"] = "MB5",
    ["MouseUp"] = "MUp",
    ["MouseDown"] = "MDown"
}

--- Translates hotkey text for display
local function translateDisplayHotkey(text)
    if HotkeyShortcuts[text] then
        text = HotkeyShortcuts[text]
    elseif string.len(text) > 5 then
        text = "..." .. string.sub(text, string.len(text) - 2, string.len(text))
    end
    return text
end

