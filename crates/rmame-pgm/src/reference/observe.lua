-- Test-only peripheral probes. No program, cartridge or MCU access. Runs through
-- whole stages also copy the work RAM and hold one byte that keeps the ship alive.
-- Use the native resolution in cabinet orientation.
if _G.pgm_started then return end
_G.pgm_started=true
local m=manager.machine
local scr=m.screens:at(1)
local main=m.devices[":maincpu"].spaces.program
local ioports=m.devices[":soundcpu"].spaces.io
local out=io.stdout
local pack=string.pack
local frames=tonumber(os.getenv("PGM_TRACE_FRAMES"))
local stride=tonumber(os.getenv("PGM_TRACE_STRIDE"))
local inputs=assert(os.getenv("PGM_TRACE_INPUT"))
assert(#inputs==frames*3)
local shield={}
for n in os.getenv("PGM_TRACE_SHIELD"):gmatch("%d+") do shield[#shield+1]=tonumber(n) end
local mix_every_line=os.getenv("PGM_TRACE_MIX")=="line"
local ports=m.ioport.ports
local switches={[17]=1,[7]=2,[60]=4,[61]=8,[62]=16,[63]=32,[50]=64,[49]=128,[47]=256,[48]=512}
local fields={}
for _,port in pairs(m.ioport.ports) do
    for _,f in pairs(port.fields) do
        local bit=switches[f.type]
        if f.player==0 and bit then fields[bit]=f end
    end
end
local speaker
for key,sound in pairs(m.sounds) do
    if sound.outputs==0 and sound.inputs>0 then
        assert(not speaker and sound.inputs==1)
        speaker=key
        sound.hook=true
    end
end
assert(speaker)
local done=false
-- One millisecond of mono samples at a time, over the private pipe only.
local block={}
local format="<"..string.rep("f",48)
emu.register_sound_update(function(buffer)
    if done or not buffer[speaker] then return end
    local samples=buffer[speaker][1]
    for i=1,#samples do
        block[#block+1]=samples[i]
        if #block==48 then
            out:write("A",pack(format,table.unpack(block)))
            block={}
        end
    end
end)
local function pulse(op,port,value)
    if not done then
        -- Use the actual sound CPU tick. A nearest-pixel timestamp can move a
        -- port write across a DAC boundary. The first pixel at this Z80 tick
        -- preserves it for every oscillator count (10 MHz > 8.4672 MHz).
        local tick=m.time:as_ticks(8467200)
        local pixel=(tick*10000000+8467199)//8467200
        out:write(op,pack("<I8BB",pixel,port&3,value&255))
    end
end
-- Keep the pass-through handlers alive for the entire measurement.
local taps={
    ioports:install_write_tap(0x8000,0x8003,"icsout",function(a,v) pulse("W",a,v) end),
    ioports:install_read_tap(0x8002,0x8003,"icsin",function(a,v) pulse("R",a,v) end),
    main:install_write_tap(0xc00008,0xc00009,"icsreset",function(a,v)
        if v==0x5050 then pulse("X",0,0) end
    end)
}
local zoom={}
for i=1,32 do zoom[i]=0 end
taps[4]=main:install_write_tap(0xb01000,0xb0103f,"zoom",function(a,v,mask)
    local index=((a-0xb01000)>>1)+1
    zoom[index]=(zoom[index]&~mask)|(v&mask)
end)
local saved_zoom=string.rep("\0",64)
local function region(address,size)
    local bytes=main:read_range(address,address+size-1,16,2)
    assert(#bytes==size)
    out:write(bytes)
end
local function reg(offset) return main:read_u16(0xb00000+offset) end
out:write("PGM-test-v3\n")
-- Reading the status port makes MAME mix up to the present and raise the
-- interrupt of any voice that has ended. The read itself changes nothing.
local function mix_each_line()
    for n=225,263+223 do
        emu.wait(scr:time_until_pos(n%264,1))
        ioports:read_u8(0x8000)
    end
end
local last=0
for frame=1,frames do
    local keys=tonumber(inputs:sub(3*frame-2,3*frame),16)
    if keys~=last then
        for _,bit in pairs(switches) do
            if (keys~last)&bit~=0 then
                assert(fields[bit],"Missing switch "..bit):set_value(keys&bit~=0 and 1 or 0)
            end
        end
        last=keys
    end
    -- Sprite DMA happens after the current image has been scanned out.
    if mix_every_line then mix_each_line() end
    emu.wait(scr:time_until_pos(223,440))
    out:write("I",pack("<I2I2I2I2",ports[":P1P2"]:read()&65535,ports[":P3P4"]:read()&65535,
        ports[":Service"]:read()&65535,ports[":DSW"]:read()&65535))
    local ctrl=reg(0xe000)
    if frame%stride==0 then
        out:write("V",pack("<I4I2I2I2I2I2I2",frame,reg(0x2000),reg(0x3000),reg(0x4000),reg(0x5000),reg(0x6000),ctrl),saved_zoom)
        region(0x900000,0x1000)
        region(0x904000,0x2000)
        region(0x907000,0x1000)
        region(0xa00000,0x1400)
        region(0xb00000,0x1000)
    end
    if ctrl&1~=0 then saved_zoom=pack("<"..string.rep("I2",32),table.unpack(zoom)) end
    emu.wait(scr:time_until_pos(224,1))
    if frame%stride==0 then
        if shield[1] then
            out:write("M")
            region(0x800000,0x20000)
        end
        local pixels=m.video:snapshot_pixels()
        assert(#pixels==448*224*4)
        out:write("P",pixels)
    end
    if shield[1] and frame>=shield[1] and main:read_u8(shield[2])<shield[4] then
        main:write_u8(shield[2],shield[3])
    end
end
done=true
for _,tap in ipairs(taps) do tap:remove() end
out:write("E")
out:flush()
m:exit()
