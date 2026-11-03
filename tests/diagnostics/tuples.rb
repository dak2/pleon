t = [1, "a"]
puts t[2]
i = 0
puts t[i]
t << 3
puts t == [1, 2, 3]
u = [1.5, :s]
puts t == u
x = 0
v = x > 0 ? t : u
