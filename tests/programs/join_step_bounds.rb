sc = Array.new(324, 9)
min = 10
c = 0
while c < 324
  if sc[c] < min
    min = sc[c]
    if min < 2
      c = 324
    end
  end
  c = c + 1
end
puts c
puts min
