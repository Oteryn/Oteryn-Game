-- Exercise both target states before folding them into Bevy's guarded Activate.
-- The original callback is loaded first. No game, mouse or player state is read.
MouseLeftButton, MouseRightButton = 1, 2
local creature, position = {}, {}
local function release(right, shift, both, suppress, target)
    local button = right and MouseRightButton or MouseLeftButton
    local action = nil
    local function emit(kind)
        assert(action == nil, 'multiple actions for one release')
        action = kind
    end
    mouseWidget = { cancelNextRelease = suppress }
    g_mouse = { isPressed = function(key) return both and key ~= button end }
    g_keyboard = { isShiftPressed = function() return shift end }
    g_game = {
        attack = function(row) assert(row == creature); emit('attack') end,
        cancelAttack = function() emit('stop') end,
        look = function(row, fromList)
            assert(row == creature and fromList)
            emit('look')
        end
    }
    modules = { game_interface = {
        createThingMenu = function(at, use, look, row)
            assert(at == position and not use and not look and row == creature)
            emit('menu')
        end
    } }
    local handled = onBattleButtonMouseRelease(
        {creature = creature, isTarget = target}, position, button)
    assert(handled == (action ~= nil))
    return action or 'ignore', mouseWidget.cancelNextRelease
end

return function()
    local codes = { ignore = 0, look = 1, menu = 2, attack = 3 }
    local bytes = {}
    for mask = 0, 15 do
        local right, shift = mask & 1 ~= 0, mask & 2 ~= 0
        local both, suppress = mask & 4 ~= 0, mask & 8 ~= 0
        local action, cancel = release(right, shift, both, suppress, false)
        local targeted, cancelTarget = release(right, shift, both, suppress, true)
        assert(targeted == (action == 'attack' and 'stop' or action))
        assert(cancel == cancelTarget)
        bytes[#bytes + 1] = string.char(assert(codes[action]) + (cancel and 4 or 0))
    end
    return table.concat(bytes)
end
