local key = "__relapsetui_place_v3"
local env = getgenv()
if env[key] then
    env[key]()
    return
end

local peers = {}
local current, name

local function report(target)
    local place, job = game.PlaceId, game.JobId
    local data = { type = "place" }
    local player = game:GetService("Players").LocalPlayer
    if player then
        data.user = player.Name
        data.display = player.DisplayName
    end
    if place > 0 then
        data.placeId = string.format("%.0f", place)
        if job ~= "" then
            data.jobId = job
        end
        if current == place then
            data.name = name
        end
    end
    for peer in peers do
        if target == nil or peer == target then
            if not peer.Connected or not pcall(peer.Send, peer, data) then
                peers[peer] = nil
            end
        end
    end
    if place <= 0 or current == place then
        return
    end
    current, name = place, nil
    task.defer(function()
        local ok, info = pcall(function()
            return game:GetService("MarketplaceService"):GetProductInfoAsync(place, Enum.InfoType.Asset)
        end)
        if ok and current == place and type(info) == "table" and type(info.Name) == "string" and info.Name ~= "" then
            name = string.sub(info.Name, 1, 255)
            report()
        end
    end)
end

local channel
local function publish()
    if channel and channel.IsPublished then
        return
    end
    channel = RelapseChannel.new("relapse-tui.place.v2")
    channel.Connected:Connect(function(connection)
        peers[connection] = true
        connection.Disconnected:Connect(function()
            peers[connection] = nil
        end)
        connection.MessageReceived:Connect(function(message)
            if type(message) ~= "table" or message.op ~= "friends" then
                return
            end
            local reply = { type = "friends", friends = {} }
            local player = game:GetService("Players").LocalPlayer
            local ok, list = pcall(function()
                return player:GetFriendsOnline(200)
            end)
            if ok and type(list) == "table" then
                for _, friend in list do
                    if #reply.friends >= 100 then
                        break
                    end
                    if type(friend) == "table" and type(friend.PlaceId) == "number" and friend.PlaceId > 0 and type(friend.GameId) == "string" and friend.GameId ~= "" then
                        table.insert(reply.friends, {
                            name = string.sub(tostring(friend.UserName), 1, 100),
                            display = string.sub(tostring(friend.DisplayName), 1, 100),
                            place = string.format("%.0f", friend.PlaceId),
                            job = friend.GameId,
                            location = string.sub(tostring(friend.LastLocation or ""), 1, 100),
                        })
                    end
                end
            else
                reply.failed = true
            end
            pcall(connection.Send, connection, reply)
        end)
        report(connection)
    end)
end

publish()

game:GetPropertyChangedSignal("PlaceId"):Connect(function()
    task.defer(report)
end)
game:GetPropertyChangedSignal("JobId"):Connect(function()
    task.defer(report)
end)

env[key] = publish
