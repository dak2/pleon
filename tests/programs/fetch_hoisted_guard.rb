ram = [4, 10, 20]
lo = 0
z = 0
pair = [3, 4]
lo, z = pair
p lo + z
x = ram[1]
r = case x
    when 5..15 then "mid"
    when 16..30 then "high"
    else "other"
    end
puts r
y = ram[9]
puts(case y
     when 10 then "ten"
     else "none"
     end)
