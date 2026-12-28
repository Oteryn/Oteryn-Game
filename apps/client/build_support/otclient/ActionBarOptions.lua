local function getFirstVisibleButton(actionBar)
    for _, button in ipairs(actionBar.tabBar:getChildren()) do
        if button:isVisible() then
            return button
        end
    end
    return nil
end

local function getPrevInvisibleButton(actionBar)
    local lastButton = nil
    for _, button in ipairs(actionBar.tabBar:getChildren()) do
        if button:isVisible() then
            return lastButton
        end
        lastButton = button
    end
    return nil
end

local function getLastVisibleButton(actionBar)
    for _, button in ipairs(actionBar.tabBar:getReverseChildren()) do
        if button:isVisible() then
            return button
        end
    end
    return nil
end

local function getNextInvisibleChild(actionBar, firstIndex)
    for i, button in ipairs(actionBar.tabBar:getChildren()) do
        if i >= firstIndex and not button:isVisible() then
            return button
        end
    end
    return nil
end

function moveActionButtons(widget)
    local dir = widget:getId()
    local actionBar = widget:getParent():getParent()
    local scroll = actionBar.actionScroll
    local tabBar = actionBar.tabBar
    local buttons = {actionBar.prevPanel.prev, actionBar.prevPanel.first, actionBar.nextPanel.next,
                     actionBar.nextPanel.last}
    local children = tabBar:getChildren()
    local reverseChildren = tabBar.getReverseChildren and tabBar:getReverseChildren() or {}
    local dimension = actionBar.isVertical and tabBar:getHeight() or tabBar:getWidth()
    local visibleCount = math.max(1, math.floor(dimension / 36))
    if dir == "next" then
        local firstVisible = getFirstVisibleButton(actionBar)
        if not firstVisible then
            return
        end
        local firstIndex = tabBar:getChildIndex(firstVisible)
        local nextInvisible = getNextInvisibleChild(actionBar, firstIndex)
        if not nextInvisible then
            return
        end
        firstVisible:setVisible(false)
        nextInvisible:setVisible(true)
        scroll:increment(36)
        actionBar.firstVisibleIndex = tabBar:getChildIndex(firstVisible) + 1
        actionBar.lastVisibleIndex = tabBar:getChildIndex(nextInvisible)
    elseif dir == "prev" then
        local prevInvisible = getPrevInvisibleButton(actionBar)
        local lastVisible = getLastVisibleButton(actionBar)
        if not prevInvisible then
            return
        end
        prevInvisible:setVisible(true)
        lastVisible:setVisible(false)
        scroll:decrement(36)
        actionBar.firstVisibleIndex = tabBar:getChildIndex(prevInvisible)
        actionBar.lastVisibleIndex = tabBar:getChildIndex(lastVisible) - 1
    elseif dir == "first" then
        for i, button in ipairs(children) do
            button:setVisible(i <= visibleCount)
        end
        actionBar.firstVisibleIndex = 1
        actionBar.lastVisibleIndex = tabBar:getChildIndex(getLastVisibleButton(actionBar))
        scroll:setValue(scroll:getMinimum())
    elseif dir == "last" then
        for i, button in ipairs(reverseChildren) do
            button:setVisible(i <= visibleCount)
        end
        actionBar.firstVisibleIndex = tabBar:getChildIndex(getFirstVisibleButton(actionBar))
        actionBar.lastVisibleIndex = #children
        scroll:setValue(scroll:getMaximum())
    end

    local prevEnabled = actionBar.firstVisibleIndex ~= 1
    local nextEnabled = actionBar.lastVisibleIndex ~= #children
    buttons[1]:setOn(prevEnabled)
    buttons[2]:setOn(prevEnabled)
    buttons[3]:setOn(nextEnabled)
    buttons[4]:setOn(nextEnabled)
end

