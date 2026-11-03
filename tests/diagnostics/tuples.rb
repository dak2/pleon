def diag_pair
  [1, "a"]
end

def diag_other
  [1.5, :s]
end

t = diag_pair
puts t[2]
i = 0
puts t[i]
t << 3
puts t == [1, 2, 3]
puts t == diag_other
x = 0
v = x > 0 ? t : diag_other
