-- Adds a mark when a value goes above its limit, or a line reports an error.
-- Run with: comchan --simulate --plot --script marks.lua --log session.log

local limits = { Temperature = 40, Pitch = 40 }
local above = {}

function on_serial(line)
	if line:lower():find("error", 1, true) then
		comchan.mark("Error reported")
	end

	for name, raw in line:gmatch("([%a_]+)%s*:%s*([^,%s]+)") do
		local value, limit = tonumber(raw), limits[name]
		if value and limit then
			-- Mark only on the way up, not on every line above the limit
			if value > limit and not above[name] then
				comchan.mark(name .. " high")
			end
			above[name] = value > limit
		end
	end
end
