def ft_sum
  a = Array.new(8, 7)
  u = 5
  8.times do |i|
    4000.times do |j|
      a[i] = a[i] + j % u
    end
  end
  a[7]
end

p ft_sum
