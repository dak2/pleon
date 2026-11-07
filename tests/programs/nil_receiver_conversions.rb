fields = "a,12,x".split(",")
puts fields[1].to_i
puts fields[2].to_i
puts fields[9].to_i
puts fields[9].to_i + 1

counts = [3, 4]
puts counts[0].to_s
puts counts[9].to_s + "|"
puts counts[9].to_s.frozen?
puts counts[1].to_f
puts counts[9].to_f

maybe = counts[5]
maybe = 7 if counts.size > 9
puts maybe.to_s + maybe.to_i.to_s
