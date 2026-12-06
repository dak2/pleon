def mask(xs, i)
  x = xs[i]
  x & 0x0f
end

p mask([0x3c, 0x12], 1)
arr = [1, 2]
x = arr[5]
p x
