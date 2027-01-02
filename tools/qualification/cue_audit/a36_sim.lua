-- Runs one Crystal onUse/onStepIn with a recorded player, so the expected result of a case is
-- what the reference script does and not what this repository says. Loaded by build_a36.py.
-- Loading is lenient (unknown names become placeholders); a run is strict: a name without a
-- stand-in stops with UNRESOLVED and the case is listed as blocked.
local rawtype = type
local type = type
unpack = table.unpack; loadstring = load
table.getn = function(t) return #t end
math.pow = function(a, b) return a ^ b end; math.mod = math.fmod
RUN, REGS, FILE, OUT = false, {}, "?", {}
W = {}
local dbg = debug
local function where()
	for l = 3, 24 do
		local i = dbg.getinfo(l, "Sl")
		if not i then break end
		if i.source:sub(1, 5) == "@data" then return i.source:sub(2) .. ":" .. i.currentline end
	end
	return FILE
end
local function unresolved(what) error("UNRESOLVED " .. tostring(what) .. " at " .. where(), 0) end
local function int(v) return type(v) == "number" and math.floor(v) or v end
local function log(...)
	local t = { W.delay or 0 }
	for _, v in ipairs({ ... }) do t[#t + 1] = (tostring(int(v)):gsub("[\t\n\r]", " ")) end
	OUT[#OUT + 1] = table.concat(t, "\t")
end
local function at(p) return int(p.x) .. "," .. int(p.y) .. "," .. int(p.z) end

-- placeholders for names of the loading phase
local M = {}
local function mock(name) return setmetatable({ __name = name }, M) end
M.__index = function(t, k)
	if type(k) == "number" then return nil end
	local name = rawget(t, "__name") .. "." .. tostring(k)
	if RUN and not name:find("^Storage") and not name:find("^GlobalStorage") and not name:find("^Condition") and not name:find("^log") and not name:find("^Spdlog") then
		unresolved(name)
	end
	local v = mock(name); rawset(t, k, v); return v
end
M.__call = function(t) if RUN and not t.__name:find("^Condition") and not t.__name:find("^log") and not t.__name:find("^Spdlog") then unresolved(t.__name) end return mock(t.__name .. "()") end
M.__tostring = function(t) return t.__name end
M.__concat = function(a, b) return tostring(a) .. tostring(b) end
M.__len = function() return 0 end
M.__add = function(a, b) return mock(tostring(a) .. "+" .. tostring(b)) end
for _, o in ipairs { "__sub", "__mul", "__div", "__mod", "__idiv", "__unm" } do
	M[o] = function(a) if RUN then unresolved("arithmetic " .. tostring(a)) end return 0 end
end
M.__lt = function(a) if RUN then unresolved("order " .. tostring(a)) end return false end
M.__le = M.__lt
setmetatable(_G, { __index = function(t, k)
	if RUN then unresolved("global " .. tostring(k)) end
	local v = mock(k); rawset(t, k, v); return v
end })

-- registrations
local function obj(kind)
	local o = { kind = kind, sel = {}, file = FILE }
	return setmetatable(o, { __index = function(_, k)
		if k == "register" then return function() REGS[#REGS + 1] = o; return true end end
		return function(self, ...)
			for _, v in ipairs { ... } do
				if type(v) == "table" and rawget(v, "x") then v = at(v) end
				o.sel[#o.sel + 1] = k .. "=" .. tostring(int(v))
			end
			return self
		end
	end })
end
for _, k in ipairs { "Action", "MoveEvent", "TalkAction", "CreatureEvent", "GlobalEvent", "Weapon", "Spell", "EventCallback" } do
	_G[k] = function() return obj(k) end
end

-- positions
Position = setmetatable({}, { __call = function(_, x, y, z)
	if type(x) == "table" then x, y, z = x.x, x.y, x.z end
	return setmetatable({ x = x or 0, y = y or 0, z = z or 0 }, PosMt)
end })
PosMt = { __index = Position,
	__eq = function(a, b) return a.x == b.x and a.y == b.y and a.z == b.z end,
	__add = function(a, b) return Position(a.x + b.x, a.y + b.y, a.z + (b.z or 0)) end,
	__sub = function(a, b) return Position(a.x - b.x, a.y - b.y, a.z - (b.z or 0)) end,
	__tostring = function(p) return at(p) end }
function Position:sendMagicEffect(id) log("effect", at(self), id); return true end
function Position:sendDistanceEffect(to, id) log("missile", at(self), at(to), id); return true end
function Position:getDistance(o)
	return math.max(math.abs(self.x - o.x), math.abs(self.y - o.y), math.abs(self.z - o.z))
end
function Position:isSightClear() return true end
function Position:sendSingleSoundEffect(id) log("sound", at(self), id) end
function Position:toString() return at(self) end

-- things
local function class(name, parent, fields)
	_G[name] = setmetatable(fields or {}, { __index = parent, __call = function(c, ...) return c.make(...) end })
	return _G[name]
end
local function object(cls, fields)
	return setmetatable(fields, { __index = function(_, k)
		local v = cls[k]
		if v == nil and RUN then unresolved(cls.NAME .. ":" .. tostring(k)) end
		return v
	end })
end
local function no() return false end
local function yes() return true end
local function none() return nil end
Thing = {}
function named(id)
	if type(id) ~= "string" then return id end
	if not BYNAME then BYNAME = {}; for n = 60000, 1, -1 do if (NAMES[n] or "") ~= "" then BYNAME[NAMES[n]:lower()] = n end end end
	return rawget(BYNAME, id:lower()) or unresolved("item name " .. id)
end
class("ItemType", nil, { NAME = "ItemType", make = function(id) return object(ItemType, { id = id }) end })
function ItemType:getName() return NAMES[int(self.id)] or unresolved("name of item " .. tostring(self.id)) end
function ItemType:getId() return self.id end
function ItemType:getArticle() return ARTICLES[int(self.id)] or "" end
function ItemType:getWeight(n) return 100 * (n or 1) end
ItemType.isStackable = function(s) return STACK[int(s.id)] or false end
ItemType.isMovable = function() unresolved("ItemType:isMovable") end

class("Item", nil, { NAME = "Item", make = function(uid)
	for _, list in pairs(W.tiles) do for _, i in ipairs(list) do if i.uid == uid then return i end end end
end })
function MakeItem(id, pos, count, aid, uid)
	return object(Item, { itemid = id, pos = pos, type = count or 1, count = count or 1, actionid = aid or 0, uid = uid or 0, mapped = pos ~= nil })
end
function Item:getId() return self.itemid end
function Item:getActionId() return self.actionid end
function Item:getUniqueId() return self.uid end
function Item:getPosition() return self.pos and Position(self.pos) or Position(W.pos) end
function Item:getCount() return self.count end
function Item:getSubType() return self.count end
Item.getFluidType = Item.getSubType
function Item:getName() return ItemType(self.itemid):getName() end
function Item:getArticle() return ItemType(self.itemid):getArticle() end
function Item:getType() return ItemType(self.itemid) end
function Item:getTile() return Tile(self:getPosition()) end
Item.isItem, Item.isCreature, Item.isPlayer, Item.isMonster, Item.isNpc, Item.isTile = yes, no, no, no, no, no
Item.isContainer, Item.isTeleport = no, function(s) return s.itemid == 1949 end
Item.decay = function(s) log("decay", s.itemid) end
Item.stopDecay = function() end
Item.setActionId = function(s, a) s.actionid = a; return true end
Item.setAttribute, Item.setDestination, Item.setDuration = yes, yes, yes
Item.getAttribute = function(s, k)
	if k == ITEM_ATTRIBUTE_ACTIONID or k == "aid" then return s.actionid end
	if k == ITEM_ATTRIBUTE_UNIQUEID or k == "uid" then return s.uid end
	unresolved("Item:getAttribute")
end
Item.getCustomAttribute = none
Item.setCustomAttribute = yes
local function drop(item)
	if not item.pos then return end
	local list = W.tiles[at(item.pos)] or {}
	for n, i in ipairs(list) do if i == item then table.remove(list, n); return end end
end
function Item:transform(id, count)
	if self.mapped then log("transform", at(self.pos), self.itemid, id) else
		if id ~= self.itemid then log("take", self.itemid, 1); log("give", id, 1) end
	end
	self.itemid = id; if count and count >= 0 then self.count = count; self.type = count end
	return true
end
function Item:remove(n)
	if self.mapped then log("vanish", at(self.pos), self.itemid); drop(self) else
		log("take", self.itemid, (n and n > 0) and n or self.count)
	end
	return true
end
function Item:moveTo(p)
	if not rawget(p, "x") then unresolved("Item:moveTo container") end
	log("move", at(self:getPosition()), at(p), self.itemid); drop(self); self.pos = Position(p)
	local key = at(p); W.tiles[key] = W.tiles[key] or {}; table.insert(W.tiles[key], self); return true
end
function Item:addItem(id, n) log("inside", id, n or 1); return MakeItem(id, nil, n) end
Container = Item

class("Tile", nil, { NAME = "Tile", make = function(x, y, z)
	local p = type(x) == "table" and x or { x = x, y = y, z = z }
	local key = at(p)
	if not W.tiles[key] then error("NEEDTILE " .. key, 0) end
	if W.tiles[key].void then return nil end
	return object(Tile, { pos = Position(p), list = W.tiles[key] })
end })
function Tile:getItemById(id) for _, i in ipairs(self.list) do if i.itemid == id then return i end end end
function Tile:getItemCountById(id) local n = 0 for _, i in ipairs(self.list) do if i.itemid == id then n = n + 1 end end return n end
function Tile:getItems() local r = {} for n, i in ipairs(self.list) do if n > 1 then r[#r + 1] = i end end return r end
function Tile:getItemCount() return math.max(#self.list - 1, 0) end
function Tile:getGround() return self.list[1] end
function Tile:getTopDownItem() return self.list[#self.list] end
Tile.getTopVisibleThing, Tile.getTopTopItem = Tile.getTopDownItem, Tile.getTopDownItem
function Tile:getThing(i) return self.list[i + 1] end
function Tile:getPosition() return self.pos end
local function here(p) return p.x == W.pos.x and p.y == W.pos.y and p.z == W.pos.z end
function Tile:getTopCreature() return here(self.pos) and PLAYER or nil end
Tile.getBottomCreature, Tile.getTopVisibleCreature = Tile.getTopCreature, Tile.getTopCreature
function Tile:getCreatures() return here(self.pos) and { PLAYER } or {} end
function Tile:getCreatureCount() return #self:getCreatures() end
Tile.hasFlag, Tile.getHouse, Tile.isItem, Tile.isTile = function() unresolved("Tile:hasFlag") end, none, no, yes
Tile.isCreature, Tile.isPlayer = no, no

Creature = { NAME = "Creature" }
class("Player", Creature, { NAME = "Player", make = function(x) if x == nil then return nil end return PLAYER end })
setmetatable(Creature, { __call = function(_, x) if x == PLAYER or x == 1 then return PLAYER end end })
Monster = setmetatable({ NAME = "Monster" }, { __index = Creature, __call = function(_, x) if type(x) == "table" and x ~= PLAYER then return x end end })
Npc = setmetatable({ NAME = "Npc" }, { __index = Creature, __call = function() end })
for _, k in ipairs { "registerEvent", "unregisterEvent", "setIcon", "removeIcon", "setDirection", "setDropLoot", "setTarget", "setReward", "setSpeed", "changeSpeed", "setForgeStack", "setMaster", "setOutfit", "setName", "setHealth", "setMaxHealth", "sendTutorial", "sendInventoryUpdate", "sendBosstiaryCooldownTimer", "setMoveLocked", "setType", "sendIconBakragore", "forgeInfluenced", "selectTarget", "searchTarget" } do
	Creature[k] = yes
end
function MakeMonster(name, p) return object(Monster, { name = name, pos = Position(p) }) end
function Monster:getName() return self.name end
function Monster:getPosition() return self.pos end
function Monster:getId() return 2 end
function Monster:remove() log("gone", self.name) end
function Monster:say(text) log("text", "say", text) end
function Monster:teleportTo(p) self.pos = Position(p) end
function Monster:setStorageValue() end
function Monster:getHealth() return 100 end
Monster.getMaxHealth = Monster.getHealth
Monster.isMonster, Monster.isPlayer, Monster.isCreature, Monster.isNpc, Monster.isItem = yes, no, yes, no, no

local function skey(k) if k == nil then unresolved("nil storage") end return tostring(int(k)) end
Player.isPlayer, Player.isCreature, Player.isMonster, Player.isNpc, Player.isItem = yes, yes, no, no, no
Player.getPlayer = function(s) return s end
Player.getMonster = none
Player.isInGhostMode, Player.isPzLocked, Player.hasFlag, Player.isInvisible, Player.isOffline = no, no, no, no, no
Player.isPremium, Player.isVip = yes, yes
Player.getParty, Player.getSlotItem, Player.getCondition, Player.getGuild, Player.getMaster = none, none, none, none, none
Player.getSummons = function() return {} end
Player.hasCondition, Player.hasMount, Player.hasOutfit, Player.hasAchievement = no, no, no, no
function Player:getName() return "$NAME" end
function Player:getId() return 1 end
Player.getGuid, Player.getAccountId = Player.getId, Player.getId
function Player:getSex() return PLAYERSEX_MALE end
function Player:getLevel() W.uses.level = true; return W.level end
function Player:getPosition() return Position(W.pos) end
function Player:getTile() return Tile(W.pos) end
function Player:getHealth() return 15000 end
Player.getMaxHealth, Player.getMana, Player.getMaxMana = Player.getHealth, Player.getHealth, Player.getHealth
function Player:getFreeCapacity() return 1000000 end
Player.getCapacity = Player.getFreeCapacity
function Player:getVocation() return object(Vocation, {}) end
Vocation = { NAME = "Vocation", getId = function() return 8 end, getBaseId = function() return 4 end,
	getBase = function(s) return s end, getName = function() return "Elite Knight" end }
function Player:getGroup() return object({ NAME = "Group", getId = function() return 1 end, getAccess = no, hasFlag = no }, {}) end
function Player:getAccountType() return 1 end
-- The home temple depends on the character, so its place is written as 0,0,0.
function Player:getTown() return object({ NAME = "Town", getTemplePosition = function() return Position(0, 0, 0) end }, {}) end
function Player:getOutfit() return { lookType = 128 } end
function Player:showTextDialog(id) log("book", type(id) == "table" and id.itemid or id) return true end
function Player:getDirection() return 0 end
function Player:getStorageValue(k)
	local key = skey(k); W.reads[key] = true
	return W.storage[key] or -1
end
function Player:setStorageValue(k, v)
	local key = skey(k); W.storage[key] = v; log("storage", key, v); return true
end
function Player:sendTextMessage(kind, text) log("text", KINDS[kind] or ("message:" .. tostring(kind)), text); return true end
function Player:sendCancelMessage(text)
	if type(text) == "number" then log("text", "returnvalue", text) else log("text", "cancel", text) end
	return true
end
function Player:say(text, kind, _, _, p)
	log("text", kind == TALKTYPE_MONSTER_SAY and "local:MonsterSay" or kind == TALKTYPE_MONSTER_YELL and "local:MonsterYell" or "say", text); return true
end
function Player:teleportTo(p) W.pos = Position(p); log("teleport", at(p)); return true end
function Player:addItem(id, n) n = n or 1
	id = named(id)
	log("give", id, n); W.items[int(id)] = (W.items[int(id)] or 0) + n; return MakeItem(id, nil, n)
end
Player.addItemStoreInbox = function(s, id, n) log("inbox", id, n or 1); return MakeItem(id, nil, n) end
function Player:addItemEx(item) log("give", item.itemid, item.count); return RETURNVALUE_NOERROR end
function Player:getItemCount(id) id = int(id); W.wants[id] = math.max(W.wants[id] or 0, 1); return W.items[id] or 0 end
function Player:getItemById(id) if self:getItemCount(id) > 0 then return MakeItem(id, nil, 1) end end
function Player:hasItem(id) return self:getItemCount(id) > 0 end
function Player:removeItem(id, n) n = n or 1; id = int(id)
	W.wants[id] = math.max(W.wants[id] or 0, n)
	if (W.items[id] or 0) < n then return false end
	W.items[id] = W.items[id] - n; log("take", id, n); return true
end
function Player:getMoney() W.wants[3043] = math.max(W.wants[3043] or 0, 1); return (W.items[3043] or 0) * 10000 end
function Player:removeMoney(n) unresolved("money " .. n) end
Player.removeMoneyBank = Player.removeMoney
function Player:addExperience(n) log("experience", n) end
function Player:addHealth(n) log("health", n) end
Player.addMana = yes
function Player:addAchievement(n) log("achievement", n); return true end
function Player:addAchievementProgress(n) log("progress", n); return true end
function Player:addMount(n) log("mount", n); return true end
function Player:addOutfit(n, a) log("outfit", n, a or 0); return true end
function Player:addOutfitAddon(n, a) log("outfit", n, a or 0); return true end
function Player:addCondition() log("condition"); return true end
Player.removeCondition = yes
function Player:addMapMark(p) log("mark", at(p)) end
function Player:kv() local function scope(name) return object({ NAME = "kv",
	scoped = function(_, s) return scope(name .. "/" .. tostring(s)) end,
	get = function(_, k) local key = name .. "/" .. tostring(k); W.reads[key] = true; return W.storage[key] end,
	remove = function(_, k) W.storage[name .. "/" .. tostring(k)] = nil end,
	set = function(_, k, v) W.storage[name .. "/" .. tostring(k)] = v; log("storage", name .. "/" .. tostring(k), v) end }, {}) end
	return scope("kv") end
PLAYER = object(Player, {})

Game = { createItem = function(id, n, p)
		id = named(id)
		local item = MakeItem(id, p and Position(p), n)
		if p then log("appear", at(p), id); local k = at(p); if not W.tiles[k] then error("NEEDTILE " .. k, 0) end table.insert(W.tiles[k], item) end
		return item
	end,
	createMonster = function(name, p) log("monster", name, at(p)); return MakeMonster(name, p) end,
	createNpc = function(name, p) log("npc", name, at(p)); return MakeMonster(name, p) end,
	getStorageValue = function(k) W.global[skey(k)] = true; return W.storage["global " .. skey(k)] or -1 end,
	setStorageValue = function(k, v) W.storage["global " .. skey(k)] = v; log("global", skey(k), v) end,
	getPlayers = function() return { PLAYER } end, getPlayerCount = function() return 1 end,
	broadcastMessage = function(t) log("text", "broadcast", t) end,
	getSpectators = function(p, _, _, a, b, c, d)
		a = a and a > 0 and a or 8; b = b and b > 0 and b or a; c = c and c > 0 and c or 6; d = d and d > 0 and d or c
		local dx, dy = W.pos.x - p.x, W.pos.y - p.y
		if W.pos.z == p.z and dx >= -a and dx <= b and dy >= -c and dy <= d then return { PLAYER } end
		return {}
	end }
Game = setmetatable(Game, { __index = function(_, k) if RUN then unresolved("Game." .. tostring(k)) end return mock("Game." .. tostring(k)) end })
logger = setmetatable({}, { __index = function() return function() end end }); Spdlog = logger
NOW = 1800000000
local calendar = os.date
os = { time = function(t) if t then unresolved("os.time of a table") end W.uses.clock = true; return NOW end,
	date = function(format, t) if RUN then W.uses.calendar = true end return calendar(format or "%c", t or NOW) end,
	getenv = function() end }
dofile, io, require = nil, nil, nil
CORE_DIRECTORY, DATA_DIRECTORY = "data", "data-global"
local real = math.random
math.random = function(a, b)
	if not RUN then return real(a or 1, b or a or 1) end
	W.uses.random = true
	if not a then return W.dice == 0 and 0 or 0.999 end
	if not b then a, b = 1, a end
	if W.dice == 0 then return a elseif W.dice == 1 then return b end
	return math.floor((a + b) / 2)
end
function addEvent(fn, delay, ...) W.queue[#W.queue + 1] = { (W.delay or 0) + delay, #W.queue, fn, { ... } }; return #W.queue end
stopEvent = function() end
BYNAME, globalStorageTable, TILEWORK = false, {}, {}
function TILEWORK.isPlayer(x) return x == PLAYER end
function TILEWORK.getTileItemById(p, id) local i = Tile(p):getItemById(id); return i or MakeItem(0, nil, 0) end
function TILEWORK.doTeleportThing(x, p)
	if x == PLAYER or x == 1 then return PLAYER:teleportTo(p) end
	if type(x) == "table" and x.itemid then return x:moveTo(p) end
	unresolved("doTeleportThing of something else")
end
function TILEWORK.doTargetCombatHealth(_, _, kind, low, high, effect)
	log("damage", kind, low, high); if effect and effect ~= CONST_ME_NONE then log("effect", at(W.pos), effect) end return true
end
function TILEWORK.doAreaCombatHealth(_, kind, p, _, low, high) log("area-damage", kind, at(p), low, high) return true end

local function csv(s, sep) local t = {} for x in s:gmatch("[^" .. sep .. "]+") do t[#t + 1] = x end return t end
local function pos(s) local t = csv(s, ","); return Position(tonumber(t[1]), tonumber(t[2]), tonumber(t[3])) end
-- reg, stand, object, tool, level, dice, storage "k=v;..", items "id:n;..", tiles "x,y,z=id/aid/uid id/aid/uid|.."
function play(reg, stand, target, index, tool, level, dice, storage, items, tiles)
	OUT = {}
	W = { pos = pos(stand), storage = {}, items = {}, tiles = {}, reads = {}, wants = {}, uses = {}, global = {}, queue = {}, level = level, dice = dice, delay = 0 }
	for _, s in ipairs(csv(storage, ";")) do local k, v = s:match("^(.-)=(.*)$"); W.storage[k] = tonumber(v) end
	for _, s in ipairs(csv(items, ";")) do local k, v = s:match("^(%d+):(%d+)$"); W.items[tonumber(k)] = tonumber(v) end
	for _, s in ipairs(csv(tiles, "|")) do
		local k, v = s:match("^(.-)=(.*)$"); local list = {}
		if v == "void" then list.void = true end
		for _, i in ipairs(v == "void" and {} or csv(v, " ")) do
			local f = csv(i, "/"); list[#list + 1] = MakeItem(tonumber(f[1]), pos(k), 1, tonumber(f[2]), tonumber(f[3]))
		end
		W.tiles[k] = list
	end
	if tool > 0 then W.items[tool] = math.max(W.items[tool] or 0, 1) end
	local o = REGS[reg]; local there = pos(target); local list = W.tiles[target]
	local thing = index > 0 and list and list[index] or nil
	RUN = true
	local n = 0
	dbg.sethook(function() n = n + 1; if n > 40 then dbg.sethook(); error("UNRESOLVED instruction limit", 0) end end, "", 1000000)
	local ok, result = pcall(function()
		local r
		local step = rawget(o, "onStepIn")
		if step then W.pos = pos(target)
			r = step(PLAYER, thing, there, pos(stand), there)
		elseif tool > 0 then
			local carried = MakeItem(tool, nil, 1)
			r = o.onUse(PLAYER, carried, Position(W.pos), thing, there, false)
		else r = o.onUse(PLAYER, thing, there, thing, there, false) end
		for _ = 1, 200 do
			table.sort(W.queue, function(a, b) if a[1] == b[1] then return a[2] < b[2] end return a[1] < b[1] end)
			local e = table.remove(W.queue, 1)
			if not e then break end
			W.delay = e[1]; if type(e[3]) == "function" and W.delay <= 3000 then e[3](table.unpack(e[4])) else log("later") end
		end
		return r
	end)
	dbg.sethook(); RUN = false
	local function keys(t) local r = {} for k, v in pairs(t) do r[#r + 1] = tostring(k) .. (type(v) == "number" and ":" .. v or "") end table.sort(r) return table.concat(r, ";") end
	return table.concat({ ok and "ok" or tostring(result), tostring(result), at(W.pos), keys(W.reads), keys(W.wants), keys(W.uses), keys(W.global), table.concat(OUT, "\n") }, "\1")
end
function registrations()
	local r = {}
	for n, o in ipairs(REGS) do
		local cb = rawget(o, "onUse") or rawget(o, "onStepIn")
		if cb and type(cb) == "function" then
			local i = dbg.getinfo(cb, "S")
			r[#r + 1] = table.concat({ n, rawget(o, "onUse") and "use" or "step_in", o.file, i.source:sub(2), i.linedefined, i.lastlinedefined, table.concat(o.sel, ";") }, "\t")
		end
	end
	return table.concat(r, "\n")
end
-- The reference libraries add methods to the same tables; the stand-ins above win over them.
local own = {}
for _, k in ipairs { "Position", "Item", "ItemType", "Tile", "Creature", "Player", "Monster", "Game" } do
	own[k] = {}; for name, v in pairs(_G[k]) do own[k][name] = v end
end
function restore()
	for k, v in pairs(TILEWORK) do rawset(_G, k, v) end
	-- The engine's things are userdata for the scripts.
	rawset(_G, "type", function(v)
		if rawtype(v) == "table" and (rawget(v, "itemid") or v == PLAYER) then return "userdata" end
		return rawtype(v)
	end)
	for k, t in pairs(own) do for name, v in pairs(t) do rawset(_G[k], name, v) end end
end
