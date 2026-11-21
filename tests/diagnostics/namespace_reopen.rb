module NsReopen
  def self.twice(n) = n * 2
end

module NsReopen
  def self.half(n) = n / 2
end

puts NsReopen.twice(1)
