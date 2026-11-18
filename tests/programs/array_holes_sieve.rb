count = 0
flags = Array.new(64, 1)
i = 2
while i < 64
  i = i + 1
  if flags[i] == 1
    j = i * i
    while j < 64
      j = j + i
      flags[j] = 0
    end
    count = count + 1
  end
end
puts count
puts flags.size
p flags[68]
puts flags[69] == 1
