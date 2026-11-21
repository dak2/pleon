module NsOuter
  LIMIT = 3
end

class NsOuter::Inner
  def limit = LIMIT
end

puts NsOuter::Inner.new.limit
