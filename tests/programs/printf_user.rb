class Receipt
  def printf(n)
    puts n + 1
  end

  def run
    printf(3)
  end
end

Receipt.new.run
