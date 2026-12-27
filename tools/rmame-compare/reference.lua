-- Only loaded in an isolated MAME 0.289 process. A machine soft reset can
-- relaunch the autoboot script while the original coroutine is still alive.
if _G.rmame_probe_started then return end
_G.rmame_probe_started = true

local m = manager.machine
local report = assert(io.open("metrics", "w"))
local ok, err = xpcall(function()
    local plan = assert(io.open("plan", "r"))
    local frames, stride, rotation, width, height = plan:read("n","n","n","n","n")
    local name = m.system.name
    local triple = name == "ppsatan"
    local screen = assert(m.screens:at(1))
    assert(#m.screens == (triple and 3 or 1) and screen:orientation() == rotation, "unexpected display")
    report:write("P ", screen.frame_period, "\n")

    -- MAME 0.289 input types. Find actual fields, including plugged-in MVS
    -- edge connectors. Never read or write the emulated program's memory.
    local switches = {[17]=1, [7]=2, [60]=4, [61]=8, [50]=16, [49]=32, [47]=64, [48]=128,
                      [62]=256, [63]=512}
    local mahjong = name == "janshin" or name == "minasan" or name == "bakatono"
    if mahjong then
        switches[7], switches[42] = nil, 2
        for index = 0, 13 do switches[77 + index] = 1024 << index end
    end
    local axis = {}
    local fields = {}
    for _, port in pairs(m.ioport.ports) do
        for _, f in pairs(port.fields) do
            local bit = switches[f.type]
            if f.player == 0 and bit then fields[bit] = f end
            if f.player == 0 and f.type >= 155 and f.type <= 163 then axis[f.type] = f end
            if name == "paceight" and port.tag == ":IN0" and f.mask == 16 then fields[32] = f end
            if name == "cellage" and port.tag == ":IN0" then
                if f.mask == 4 then fields[4] = f end
                if f.mask == 32 then fields[16] = f end
            end
        end
    end

    -- Capture the emulated speaker bus before host routing. Keep only energy
    -- and peaks per 20 ms bin. Mono speaker power equals duplicated stereo.
    local tag
    for key, sound in pairs(m.sounds) do
        if sound.outputs == 0 and sound.inputs > 0 then
            assert(not tag and sound.inputs <= 2, "unexpected speaker layout")
            tag = key
            sound.hook = true
        end
    end
    assert(tag, "no speaker")
    local count, energy, peak, rails = 0, 0, 0, 0
    local abs, max = math.abs, math.max
    local done = false
    emu.register_sound_update(function(buffer)
        if done or not buffer[tag] then return end
        local left = buffer[tag][1]
        local right = buffer[tag][2] or left
        for i = 1, #left do
            local l, r = left[i], right[i]
            energy = energy + (l*l + r*r) * 0.5
            local top = max(abs(l), abs(r))
            peak = max(peak, top)
            if top >= 32767/32768 then rails = rails + 1 end
            count = count + 1
            if count == 960 then
                report:write("A ", energy/960, " ", peak, " ", rails, "\n")
                count, energy, peak, rails = 0, 0, 0, 0
            end
        end
    end)

    -- Each of 8x6 cells has 16 evenly spaced point samples. The top and
    -- bottom bands usually cover score/health/credit and other HUD details.
    local offsets = {}
    local sources = {}
    local function prepare(w, h)
        local portrait = rotation == 90 or rotation == 270
        assert((triple and w*2 == width and h*2 == height) or
               (w == (portrait and height or width) and h == (portrait and width or height)),
               ("incompatible raster %dx%d"):format(w, h))
        for cell = 0, 47 do
            for sub = 0, 15 do
                local x = ((cell%8*4 + sub%4)*2+1)*width//64
                local y = ((cell//8*4 + sub//4)*2+1)*height//48
                if rotation == 270 then x,y = w-1-y,x
                elseif rotation == 90 then x,y = y,h-1-x
                elseif rotation == 180 then x,y = w-1-x,h-1-y
                elseif name == "cellage" then x = w-1-x end
                local source = 1
                if triple then
                    if y < h then
                        x = x - w//2
                        if x < 0 or x >= w then source = 0 end
                    else
                        source = x < w and 2 or 3
                        x,y = x%w,y-h
                    end
                end
                sources[#sources+1] = source
                offsets[#offsets+1] = 1 + 4*(x + y*w)
            end
        end
    end
    local unpack = string.unpack
    local cells = {}
    local function probe(frame)
        local top, w, h = screen:pixels()
        local pixels = {top}
        if triple then
            for i = 1, 3 do pixels[i] = m.screens[":screen."..(i-1)]:pixels() end
        end
        if not offsets[1] then prepare(w, h) end
        local hud, field = 0, 0
        for cell = 0, 47 do
            local lum, hash = 0, 0
            for i = cell*16+1, cell*16+16 do
                local image = pixels[sources[i]]
                local rgb = image and (unpack("I4", image, offsets[i]) & 0xffffff) or 0
                hash = (hash*65599 + rgb) & 0xffffffff
                lum = lum + 77*(rgb>>16) + 150*((rgb>>8)&255) + 29*(rgb&255)
            end
            cells[cell+1] = lum//4096
            if cell < 8 or cell >= 40 then hud = (hud*65599 + hash) & 0xffffffff
            else field = (field*65599 + hash) & 0xffffffff end
        end
        report:write("V ", frame, " ", hud, " ", field, " ", table.concat(cells, " "), "\n")
    end
    local previous, x, y = 0, 0, 0
    for frame = 1, frames do
        local mask = assert(plan:read("n"))
        if name == "irrmaze" or name == "popbounc" then
            local dx = ((mask >> 4)&1) - ((mask >> 5)&1)
            local dy = ((mask >> 7)&1) - ((mask >> 6)&1)
            if name == "irrmaze" then
                x, y = (x-2*dx)&255, (y-2*dy)&255
                axis[162]:set_value(x)
                axis[163]:set_value(y)
                mask = mask & ~240
            else
                x = (x+5*dx)&255
                axis[160]:set_value(x)
            end
        elseif triple and mask & 4 ~= 0 then
            -- In 0.289 an analog override replaces the entire port. Leave
            -- the shared X/contact word alone so bit 15 reaches the game.
            axis[156]:set_value(frame%6*27+11)
        end
        for _, bit in pairs(switches) do
            if (previous ~ mask) & bit ~= 0 then
                assert(fields[bit], "missing input " .. bit):set_value((mask & bit ~= 0) and 1 or 0)
            end
        end
        previous = mask
        emu.wait(screen.frame_period)
        if triple then
            local contact = mask & 4 ~= 0
            local expected = 32 + (contact and 0x8000 or 0)
            assert(m.ioport.ports[":TOUCH1_X"]:read() == expected,
                   "P1 contact or X coordinate differs from input plan")
            if contact then
                assert(m.ioport.ports[":TOUCH1_Y"]:read() == frame%6*27+11,
                       "P1 touch Y differs from input plan")
            end
        end
        if frame % stride == 0 then probe(frame) end
    end
    done = true
    plan:close()
end, debug.traceback)
if not ok then print(err) end
report:write(ok and "END\n" or "ERROR\n")
report:close()
m:exit()
