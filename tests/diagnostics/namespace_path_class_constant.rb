module NsPc
  class Box
    ITEMS = [1, 2]
  end

  SIZES = [Box::ITEMS.size]
end

puts NsPc::SIZES[0]
