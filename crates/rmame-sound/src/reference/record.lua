-- Records what a game writes to its Yamaha chip while MAME plays it, in the
-- form that ymfm.cpp reads. Coins, start and fire are pressed on a schedule.
if _G.recording then return end
_G.recording = true
local m = manager.machine
local cpu = m.devices[":audiocpu"].spaces
local out = assert(io.open(assert(os.getenv("YM_STREAM")), "wb"))
local frames = tonumber(os.getenv("YM_FRAMES"))
local neogeo = m.devices[":ymsnd"] ~= nil

local function rom(suffix)
    local found
    for tag, region in pairs(m.memory.regions) do
        if tag:sub(-#suffix) == suffix and region.size > 1 then found = region end
    end
    if not found then return out:write(string.pack("<I4", 0)) end
    out:write(string.pack("<I4", found.size))
    local block = {}
    for at = 0, found.size - 1, 4 do
        block[#block + 1] = string.pack("<I4", found:read_u32(at))
        if #block == 8192 then out:write(table.concat(block)); block = {} end
    end
    out:write(table.concat(block))
end
out:write(string.char(neogeo and 2 or 1))
if neogeo then rom("ymsnd:adpcma"); rom("ymsnd:adpcmb") else out:write(string.pack("<I4I4", 0, 0)) end

local clock, divider = 3579545, 64
if neogeo then clock, divider = 8000000, 144 end
local last = 0
local function record(port, data)
    local now = m.time:as_ticks(clock) // divider
    out:write(string.pack("<I4BB", now - last, port, data))
    last = now
end
local tap
if neogeo then
    tap = cpu.io:install_write_tap(0, 0xffff, "ym", function(a, v)
        if a & 0xfc == 4 then record(a & 3, v & 255) end
    end)
else
    tap = cpu.program:install_write_tap(0xf000, 0xf001, "ym", function(a, v) record(a & 1, v & 255) end)
end

local keys = {[17] = "coin", [7] = "start", [60] = "fire", [50] = "right"}
local fields = {}
for _, port in pairs(m.ioport.ports) do
    for _, field in pairs(port.fields) do
        if field.player == 0 and keys[field.type] then fields[keys[field.type]] = field end
    end
end
local function press(key, down) if fields[key] then fields[key]:set_value(down and 1 or 0) end end
for frame = 1, frames do
    press("coin", frame % 1200 >= 900 and frame % 1200 < 906)
    press("start", frame >= 960 and frame % 120 < 6)
    press("fire", frame >= 1000 and frame % 18 < 6)
    press("right", frame >= 1500 and frame % 300 < 90)
    emu.wait_next_frame()
end
tap:remove()
record(0xff, 0)
out:close()
m:exit()
