-- telemetry.lua — example ComChan script
--
-- Top-level variables persist between callbacks; use them for state.
-- With --csv, plotted names become columns. The CSV header is fixed by the
-- first row written, so plot every name you need from the first line on.

local fan_on = false

function on_start()
	comchan.log("telemetry.lua loaded")
end

function on_serial(line)
	-- "Temperature: 21.5, Humidity: ..." -> the text up to the first comma.
	-- tonumber() must accept all of it (surrounding spaces are fine), so noisy
	-- input like "45oops" is rejected instead of read as 45.
	local raw = line:match("^Temperature:([^,]*)")
	local temp = raw and tonumber(raw)

	-- Ignore truncated or noisy lines instead of raising a script error.
	-- tonumber() also yields nan (LuaJIT) and +/-inf (e.g. "1e999"), so reject
	-- anything non-finite before it reaches the plot.
	if not temp or temp ~= temp or temp == math.huge or temp == -math.huge then
		return
	end

	comchan.plot("temp_c", temp)

	-- Act only when crossing a threshold, not on every sample (hysteresis).
	if temp > 40.0 and not fan_on then
		fan_on = true
		comchan.log("too hot: " .. temp)
		comchan.write("FAN:ON\n")
	elseif temp < 35.0 and fan_on then
		fan_on = false
		comchan.log("cooled down: " .. temp)
		comchan.write("FAN:OFF\n")
	end
end
