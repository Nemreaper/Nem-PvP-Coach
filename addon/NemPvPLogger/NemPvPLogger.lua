-- luacheck: read globals C_CVar C_PvP C_Timer CreateFrame Enum GetBattlefieldStatus GetMaxBattlefieldID
-- luacheck: read globals GetNumArenaOpponentSpecs GetNumGroupMembers hooksecurefunc InCombatLockdown
-- luacheck: read globals IsInInstance LoggingCombat
local _, ns = ...

local DEFAULT_CONFIG = {
    arena2v2 = true,
    arena3v3 = true,
    soloShuffle = true,
    ratedBG = true,
    bgBlitz = true,
    unratedBG = false,
}

local function getConfigValue(key)
    local cfg = ns.Config
    if type(cfg) == "table" and cfg[key] ~= nil then
        return cfg[key] and true or false
    end
    return DEFAULT_CONFIG[key] and true or false
end

local STOP_RETRY_DELAY = 2.5
local STOP_RETRY_MAX_ATTEMPTS = 6

local nemStarted = false
local inSelfCall = false
local stopRetryGen = 0
local stopRetriesRemaining = 0
local stopRetryScheduled = false
local pendingACL = false
local bgMatchActive = false

local function callLoggingCombat(...)
    if not LoggingCombat then
        return nil
    end
    inSelfCall = true
    local ok, result = pcall(LoggingCombat, ...)
    inSelfCall = false
    if ok then
        return result
    end
    return nil
end

local function queryLogging()
    return callLoggingCombat()
end

local function cancelStopRetries()
    stopRetryGen = stopRetryGen + 1
    stopRetriesRemaining = 0
    stopRetryScheduled = false
end

if hooksecurefunc then
    hooksecurefunc("LoggingCombat", function(enable)
        if not inSelfCall and enable ~= nil then
            nemStarted = false
            cancelStopRetries()
        end
    end)
end

local function ensureAdvancedCombatLogging()
    if not (C_CVar and C_CVar.GetCVarBool and C_CVar.SetCVar) then
        return
    end
    if C_CVar.GetCVarBool("advancedCombatLogging") then
        pendingACL = false
        return
    end
    if InCombatLockdown and InCombatLockdown() then
        pendingACL = true
        return
    end
    pcall(C_CVar.SetCVar, "advancedCombatLogging", "1")
    pendingACL = false
end

local function isMatchStatePopulated()
    if C_PvP and C_PvP.GetActiveMatchState then
        local state = C_PvP.GetActiveMatchState()
        return state ~= nil and state > 0
    end
    return false
end

local function isSoloRBG()
    return C_PvP
        and ((C_PvP.IsSoloRBG and C_PvP.IsSoloRBG()) or (C_PvP.IsRatedSoloRBG and C_PvP.IsRatedSoloRBG()))
end

-- Returns:
--   "none"    when definitely outside a PvP instance
--   "pending" when inside a PvP instance whose bracket/rated state is not yet populated
--   or one of the 6 mode keys:
--     "arena2v2", "arena3v3", "soloShuffle", "ratedBG", "bgBlitz", "unratedBG"
local function detectPvPMode()
    local inInstance, instanceType = IsInInstance()
    if not inInstance or (instanceType ~= "arena" and instanceType ~= "pvp") then
        bgMatchActive = false
        return "none"
    end

    if instanceType == "arena" then
        bgMatchActive = false
        if C_PvP and C_PvP.IsSoloShuffle and C_PvP.IsSoloShuffle() then
            return "soloShuffle"
        end

        if GetBattlefieldStatus then
            local maxID = (GetMaxBattlefieldID and GetMaxBattlefieldID()) or 3
            for i = 1, maxID do
                local status, _, teamSize = GetBattlefieldStatus(i)
                if status == "active" then
                    if teamSize == 2 then
                        return "arena2v2"
                    elseif teamSize == 3 then
                        return "arena3v3"
                    end
                end
            end
        end

        local numOpponents = GetNumArenaOpponentSpecs and GetNumArenaOpponentSpecs() or 0
        if numOpponents == 2 then
            return "arena2v2"
        elseif numOpponents == 3 then
            return "arena3v3"
        end

        if C_PvP and C_PvP.GetActiveMatchBracket and isMatchStatePopulated() then
            local bracket = C_PvP.GetActiveMatchBracket()
            if bracket == 0 then
                return "arena2v2"
            elseif bracket == 1 then
                return "arena3v3"
            elseif bracket == 6 then
                return "soloShuffle"
            end
        end

        if isMatchStatePopulated() then
            local numGroup = GetNumGroupMembers and GetNumGroupMembers() or 0
            if numGroup == 2 then
                return "arena2v2"
            elseif numGroup == 3 then
                return "arena3v3"
            end
        end

        -- Arena is active but bracket/roster size is not yet populated.
        -- Defer until PVP_MATCH_ACTIVE / UPDATE_BATTLEFIELD_STATUS / GROUP_ROSTER_UPDATE / ARENA_OPPONENT_UPDATE.
        return "pending"
    end

    -- Battleground (instanceType == "pvp")
    if isSoloRBG() then
        return "bgBlitz"
    end

    local matchState = C_PvP and C_PvP.GetActiveMatchState and C_PvP.GetActiveMatchState()
    local engagedValue = (Enum and Enum.PvPMatchState and Enum.PvPMatchState.Engaged) or 3
    local bgSettled = bgMatchActive or (type(matchState) == "number" and matchState >= engagedValue)
    if not bgSettled then
        return "pending"
    end

    if C_PvP and C_PvP.IsRatedBattleground and C_PvP.IsRatedBattleground() then
        return "ratedBG"
    end

    if GetBattlefieldStatus then
        local maxID = (GetMaxBattlefieldID and GetMaxBattlefieldID()) or 3
        for i = 1, maxID do
            local status, _, _, registeredMatch = GetBattlefieldStatus(i)
            if status == "active" and registeredMatch == true then
                return "ratedBG"
            end
        end
    end

    return "unratedBG"
end

local function scheduleNextStopRetry(gen)
    if stopRetryScheduled or stopRetriesRemaining <= 0 then
        return
    end
    if not (C_Timer and C_Timer.After) then
        return
    end
    stopRetryScheduled = true
    C_Timer.After(STOP_RETRY_DELAY, function()
        if gen ~= stopRetryGen then
            return
        end
        stopRetryScheduled = false
        if not nemStarted then
            cancelStopRetries()
            return
        end
        local mode = detectPvPMode()
        if mode == "pending" or (mode ~= "none" and getConfigValue(mode)) then
            cancelStopRetries()
            return
        end
        if queryLogging() == false then
            nemStarted = false
            cancelStopRetries()
            return
        end
        local stopped = callLoggingCombat(false)
        if stopped == false or queryLogging() == false then
            nemStarted = false
            cancelStopRetries()
            return
        end
        stopRetriesRemaining = stopRetriesRemaining - 1
        if stopRetriesRemaining > 0 then
            scheduleNextStopRetry(gen)
        end
    end)
end

local function beginStopRetries()
    if stopRetryScheduled then
        return
    end
    stopRetryGen = stopRetryGen + 1
    stopRetriesRemaining = STOP_RETRY_MAX_ATTEMPTS
    scheduleNextStopRetry(stopRetryGen)
end

local function evaluate()
    local mode = detectPvPMode()

    if mode == "pending" then
        if nemStarted and queryLogging() == false then
            nemStarted = false
            cancelStopRetries()
        end
        return
    end

    if mode ~= "none" and getConfigValue(mode) then
        cancelStopRetries()
        ensureAdvancedCombatLogging()

        local current = queryLogging()
        if current == false then
            nemStarted = false
            local started = callLoggingCombat(true)
            if started == true then
                nemStarted = true
            end
        end
        return
    end

    -- Outside PvP ("none") or inside a definitively classified disabled PvP mode.
    pendingACL = false
    if nemStarted then
        if queryLogging() == false then
            nemStarted = false
            cancelStopRetries()
            return
        end

        local stopped = callLoggingCombat(false)
        if stopped == false or queryLogging() == false then
            nemStarted = false
            cancelStopRetries()
        else
            beginStopRetries()
        end
    end
end

local frame = CreateFrame("Frame")
frame:RegisterEvent("PLAYER_ENTERING_WORLD")
frame:RegisterEvent("ZONE_CHANGED_NEW_AREA")
frame:RegisterEvent("PVP_MATCH_STATE_CHANGED")
frame:RegisterEvent("PVP_MATCH_ACTIVE")
frame:RegisterEvent("UPDATE_BATTLEFIELD_STATUS")
frame:RegisterEvent("GROUP_ROSTER_UPDATE")
frame:RegisterEvent("ARENA_OPPONENT_UPDATE")
frame:RegisterEvent("PLAYER_REGEN_ENABLED")
frame:SetScript("OnEvent", function(_, event)
    if event == "PLAYER_REGEN_ENABLED" then
        if pendingACL then
            evaluate()
        end
        return
    end
    if event == "PLAYER_ENTERING_WORLD" or event == "ZONE_CHANGED_NEW_AREA" then
        bgMatchActive = false
    elseif event == "PVP_MATCH_ACTIVE" then
        local inInstance, instanceType = IsInInstance()
        if inInstance and instanceType == "pvp" then
            bgMatchActive = true
        end
    end
    evaluate()
end)
