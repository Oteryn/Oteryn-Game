-- Only model the widget touched by console.lua. No image is loaded.
local button = {}
function button:setImageSource(image)
    self.image = image
end
consolePanel = {}
function consolePanel:getChildById(id)
    assert(id == 'sayModeButton')
    return button
end

return function(index, click, chatCommandSayMode)
    button.sayMode = index
    button.image = SayModes[index].image
    local speaktypedesc
    if click then
        sayModeChange()
    else
        -- SEND_BRANCH
    end
    assert(button.image == SayModes[button.sayMode].image)
    return SayModes[index].speakTypeDesc, SayModes[button.sayMode].speakTypeDesc
end
