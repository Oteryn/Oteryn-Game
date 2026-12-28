-- Adapter for OTClient's moveActionButtons. The model exposes only the widget
-- methods used by ActionBarOptions.lua. Outputs are zero-based slot indices.
local visible = {}
local item = {}
item.__index = item
function item:isVisible() return visible[self.index] end
function item:setVisible(value) visible[self.index] = value end
function item:setOn(value) self.enabled = value end
function item:getId() return self.id end
local tab = {}
function tab:getChildren() return self.children end
function tab:getReverseChildren() return self.reverse end
function tab:getChildIndex(child) return child.index end
function tab:getWidth() return self.dimension end
function tab:getHeight() return self.dimension end
local scroll = {}
function scroll:getMinimum() return 0 end
function scroll:getMaximum() return self.limit end
function scroll:setValue(value) self.value = value end
function scroll:increment(n) self.value = self.value + n end
function scroll:decrement(n) self.value = self.value - n end
local bar = { tabBar=tab, actionScroll=scroll }
local panel = { getParent=function() return bar end }
function item:getParent() return panel end
local buttons = {}
for _, id in ipairs({"prev","first","next","last"}) do
    buttons[id] = setmetatable({id=id},item)
end
bar.prevPanel = buttons
bar.nextPanel = buttons
local function run(n,width,offset,id,vertical)
    bar.isVertical=vertical
    tab.dimension=width*36
    scroll.value=offset*36
    scroll.limit=(n-width)*36
    bar.firstVisibleIndex=offset+1
    bar.lastVisibleIndex=offset+width
    for i=1,n do visible[i]=i>offset and i<=offset+width end
    for _,button in pairs(buttons) do button.enabled=nil end
    moveActionButtons(buttons[id])
    local first=bar.firstVisibleIndex
    local last=bar.lastVisibleIndex
    assert(last-first+1==width and first>=1 and last<=n)
    assert(scroll.value==(first-1)*36)
    for i=1,n do assert(visible[i]==(i>=first and i<=last)) end
    if buttons.prev.enabled~=nil then
        assert(buttons.prev.enabled==(first~=1) and buttons.first.enabled==buttons.prev.enabled)
        assert(buttons.next.enabled==(last~=n) and buttons.last.enabled==buttons.next.enabled)
    end
    return first-1
end
return function(maxSlots)
    local out={}
    for n=1,maxSlots do
        tab.children={}
        tab.reverse={}
        for i=1,n do
            local child=setmetatable({index=i},item)
            tab.children[i]=child
            tab.reverse[n-i+1]=child
        end
        for width=1,n do
            for offset=0,n-width do
                for _,id in ipairs({"prev","first","next","last"}) do
                    local result=run(n,width,offset,id,false)
                    assert(result==run(n,width,offset,id,true))
                    out[#out+1]=string.char(result)
                end
            end
        end
    end
    return table.concat(out)
end
